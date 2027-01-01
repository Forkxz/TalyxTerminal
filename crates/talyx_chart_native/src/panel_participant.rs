//! Chart-owned transport-free mounted panel participant for a future native
//! workspace Save coordinator. Mirrors the original module.tsx prepareSave,
//! panelStateOf, and store.ts settleCharts boundary; no Host calls or writer
//! permission. Shell must authenticate real generations, dispatch intents,
//! commit/rollback across stores and verify a receipt independently.
use crate::{
    controls::Action,
    drawing_commit::{Draft, DrawingOutcome, DrawingReview, SentDrawing, StoredDraft, StoredKey},
    feed::Feed,
};
use egui_charts::widget::Chart;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const MAX_REV: u64 = 1 << 53;
fn id_ok(v: &str) -> bool {
    !v.is_empty() && v.len() <= 256 && !v.chars().any(char::is_control)
}
fn chart_id_ok(v: &str) -> bool {
    (1..=128).contains(&v.len())
        && v.as_bytes()[0].is_ascii_alphanumeric()
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}
fn revision(v: &Value) -> Option<u64> {
    v.as_u64().filter(|r| *r < MAX_REV)
}
fn digest(v: &Value) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(v).expect("JSON serializable"))
    )
}

/// Opaque identities supplied by the authenticated embedding Host. Merely
/// constructing this struct confers no permissions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelBinding {
    pub workspace_id: String,
    pub panel_id: String,
    pub host_boot: String,
    pub presentation: String,
    pub module_generation: String,
    pub owner_generation: String,
}
impl PanelBinding {
    fn valid(&self) -> bool {
        [
            &self.workspace_id,
            &self.panel_id,
            &self.host_boot,
            &self.presentation,
            &self.module_generation,
            &self.owner_generation,
        ]
        .into_iter()
        .all(|s| id_ok(s))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PanelState {
    value: Value,
    ids: Vec<String>,
}
impl PanelState {
    /// Parse the original Chart PanelState v1 (inside its module envelope).
    /// Require full exact inventory; never fall back to a saved revision for a
    /// missing live chart. Preserve every opaque state/layout field.
    pub fn parse(value: Value) -> Result<Self, &'static str> {
        if value["version"].as_u64() != Some(1) {
            return Err("Unknown Chart panel state version");
        }
        let layout = value["layout"].as_object().ok_or("Missing Chart layout")?;
        let ids = layout
            .get("charts")
            .and_then(Value::as_array)
            .ok_or("Missing layout charts")?;
        if ids.is_empty() || ids.len() > 8 {
            return Err("Invalid Chart panel inventory");
        }
        let mut seen = BTreeSet::new();
        let mut ordered = Vec::new();
        for id in ids {
            let id = id
                .as_str()
                .filter(|id| chart_id_ok(id))
                .ok_or("Invalid Chart identity")?;
            if !seen.insert(id) {
                return Err("Duplicate Chart identity");
            }
            ordered.push(id.to_owned());
        }
        if !layout
            .get("active")
            .and_then(Value::as_str)
            .is_some_and(|id| seen.contains(id))
        {
            return Err("Active Chart outside panel inventory");
        }
        let revisions = value["revisions"]
            .as_object()
            .ok_or("Missing Chart revisions")?;
        if revisions.len() != ordered.len()
            || ordered
                .iter()
                .any(|id| revisions.get(id).and_then(revision).is_none())
        {
            return Err("Incomplete or out-of-scope Chart revisions");
        }
        Ok(Self {
            value,
            ids: ordered,
        })
    }
    pub fn value(&self) -> &Value {
        &self.value
    }
    pub fn chart_ids(&self) -> &[String] {
        &self.ids
    }
    pub fn revision(&self, id: &str) -> Option<u64> {
        self.value["revisions"].get(id).and_then(revision)
    }
    fn capture(&self, revisions: &BTreeMap<String, u64>) -> Result<Self, &'static str> {
        if revisions.len() != self.ids.len()
            || self
                .ids
                .iter()
                .any(|id| !revisions.get(id).is_some_and(|r| *r < MAX_REV))
        {
            return Err("Incomplete live revision inventory");
        }
        let mut value = self.value.clone();
        value["revisions"] = json!(revisions);
        Self::parse(value)
    }
}

/// Immutable reviewed command, bound to one mounted panel, chart, stream
/// generation and local operation sequence. Not a network authorization.
#[derive(Debug, Clone, PartialEq)]
pub struct EditIntent {
    binding: PanelBinding,
    epoch: u64,
    sequence: u64,
    expectation: DrawingReview,
}
impl EditIntent {
    pub fn chart_id(&self) -> &str {
        self.expectation.chart_id()
    }
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
    pub fn action(&self) -> Action {
        self.expectation.action()
    }
    pub fn review(&self) -> &DrawingReview {
        &self.expectation
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
}
#[derive(Debug, Clone, PartialEq)]
enum EditPhase {
    Reviewed,
    Sent(SentDrawing),
}
struct PendingEdit {
    intent: EditIntent,
    phase: EditPhase,
}
/// Borrowed exact staged intent and whether it has been dispatched.
/// The intent is not network authority; the owner must independently verify
/// its actual lease before sending.
pub struct PendingEditView<'a> {
    pub intent: &'a EditIntent,
    pub sent: bool,
}
/// Retain exact terminal outcome for the owning editor, including failure
/// across disconnect or explicit Stop Tracking. Not a confirmed workspace save.
pub struct CompletedEdit {
    pub intent: EditIntent,
    pub outcome: DrawingOutcome,
}
/// Immutable per-chart view. No duplicate Shell review state or sent ledger.
pub struct SlotEditView<'a> {
    feed: &'a Feed,
    epoch: u64,
    pub current: bool,
    pub ready: bool,
    pub pending: Option<PendingEditView<'a>>,
    pub completed: Option<&'a CompletedEdit>,
    pub failure: Option<&'a str>,
    pub local_uncommitted: bool,
    pub sent_drawings: &'a BTreeSet<usize>,
    pub sent_stored: &'a BTreeSet<StoredKey>,
}
impl<'a> SlotEditView<'a> {
    pub fn feed(&self) -> &'a Feed {
        self.feed
    }
    /// Same shared exact local geometry retirement as standalone. Never
    /// retire a previous connection's draft, a foreign selection or an
    /// unresolved result. Caller still reports remaining local dirty work.
    pub fn retire_confirmed_local(&self, chart: &mut Chart) -> bool {
        if !self.current {
            return false;
        }
        let Some(c) = self.completed else {
            return false;
        };
        if c.intent.epoch() != self.epoch
            || self.feed.revision != c.intent.review().revision().checked_add(1)
            || self.feed.drawing_group.as_deref() != Some(c.intent.review().group())
            || !self
                .feed
                .document
                .as_ref()
                .is_some_and(|doc| doc.id == c.intent.chart_id())
        {
            return false;
        }
        match c.intent.review() {
            DrawingReview::Add(d) => d.retire_confirmed_local(chart, &c.outcome),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Observation {
    revision: u64,
    group: String,
    records: Value,
}
struct Slot {
    epoch: u64,
    observation: Option<Observation>,
    last_verified: Option<Observation>,
    pending: Option<PendingEdit>,
    failure: Option<String>,
    local_uncommitted: bool,
    sent_drawings: BTreeSet<usize>,
    sent_stored: BTreeSet<StoredKey>,
    completed: Option<CompletedEdit>,
}
impl Default for Slot {
    fn default() -> Self {
        Self {
            epoch: 0,
            observation: None,
            last_verified: None,
            pending: None,
            failure: None,
            local_uncommitted: false,
            sent_drawings: BTreeSet::new(),
            sent_stored: BTreeSet::new(),
            completed: None,
        }
    }
}
impl Slot {
    fn was_sent(&self, review: &DrawingReview) -> bool {
        match review {
            DrawingReview::Add(d) => self.sent_drawings.contains(&d.local_id),
            DrawingReview::Stored(d) => self.sent_stored.contains(&d.key()),
        }
    }
    fn record_sent(&mut self, review: &DrawingReview) {
        match review {
            DrawingReview::Add(d) => {
                self.sent_drawings.insert(d.local_id);
            }
            DrawingReview::Stored(d) => {
                self.sent_stored.insert(d.key());
            }
        }
    }
    fn finish(&mut self, outcome: DrawingOutcome) {
        debug_assert!(outcome.terminal());
        if let Some(p) = self.pending.take()
            && matches!(p.phase, EditPhase::Sent(_))
        {
            if outcome != DrawingOutcome::Confirmed {
                self.failure = Some(outcome.label());
            }
            self.completed = Some(CompletedEdit {
                intent: p.intent,
                outcome,
            });
        }
    }
    fn retire_pending(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| matches!(p.phase, EditPhase::Sent(_)))
        {
            self.finish(DrawingOutcome::OutcomeUnknown);
        } else {
            self.pending = None;
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Settle {
    Ready,
    Waiting(Vec<String>),
    Blocked(Vec<String>),
}
/// Exact original Host SavedInfo.revision: lowercase SHA256 of snapshot
/// content, or None for an unsaved workspace. Not a numeric Chart revision.
/// Parsing is shape validation only; coordinator verifies the actual Host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRevision(Option<String>);
impl WorkspaceRevision {
    pub fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        match value {
            None => Ok(Self(None)),
            Some(hash)
                if hash.len() == 64
                    && hash
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
            {
                Ok(Self(Some(hash.to_owned())))
            }
            _ => Err("Invalid Host snapshot revision"),
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        self.0.as_deref()
    }
}
/// Workspace coordinator's actual operation binding; expected revision refers
/// to the Host snapshot, not an individual Chart document revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveOperation {
    pub id: String,
    pub binding: PanelBinding,
    pub expected_workspace_revision: WorkspaceRevision,
}
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedPanel {
    operation: SaveOperation,
    sequence: u64,
    state: PanelState,
    observations: BTreeMap<String, (u64, Observation)>,
    digest: String,
}
impl PreparedPanel {
    pub fn state(&self) -> &PanelState {
        &self.state
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn operation(&self) -> &SaveOperation {
        &self.operation
    }
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}
/// This is the *coordinator-provided* exact confirmed persisted outcome.
/// This module checks equality, not authenticity and not atomicity. A future
/// authorized Shell writer must verify real Host + module commit independently.
#[derive(Debug, Clone, PartialEq)]
pub struct VerifiedCommitReceipt {
    pub operation: SaveOperation,
    pub capture_sequence: u64,
    pub panel_digest: String,
    pub persisted_panel_state: Value,
    pub workspace_revision: WorkspaceRevision,
}

/// No transport, no writes, no auth tokens. Each mounted panel owns exactly
/// one instance. Recreate on changes to host/presentation/module generation;
/// a coordinator must retain unresolved failures from retired instances and
/// explicitly reconcile them before any new writer is admitted. Rebinding
/// must not be used to forget a dispatched-but-unconfirmed mutation.
pub struct ChartPanelParticipant {
    binding: PanelBinding,
    saved: PanelState,
    workspace_revision: WorkspaceRevision,
    slots: BTreeMap<String, Slot>,
    seq: u64,
    prepared: Option<PreparedPanel>,
}
impl ChartPanelParticipant {
    pub fn new(
        binding: PanelBinding,
        saved: PanelState,
        workspace_revision: WorkspaceRevision,
    ) -> Result<Self, &'static str> {
        if !binding.valid() {
            return Err("Invalid mounted panel scope");
        }
        let slots = saved
            .ids
            .iter()
            .map(|id| (id.clone(), Slot::default()))
            .collect();
        Ok(Self {
            binding,
            saved,
            workspace_revision,
            slots,
            seq: 0,
            prepared: None,
        })
    }
    pub fn binding(&self) -> &PanelBinding {
        &self.binding
    }
    pub fn workspace_revision(&self) -> &WorkspaceRevision {
        &self.workspace_revision
    }
    pub fn saved_state(&self) -> &PanelState {
        &self.saved
    }
    fn next_seq(&mut self) -> Result<u64, &'static str> {
        self.seq = self
            .seq
            .checked_add(1)
            .ok_or("Operation sequence exhausted")?;
        Ok(self.seq)
    }
    fn slot(&mut self, id: &str, epoch: u64) -> Result<&mut Slot, &'static str> {
        let slot = self.slots.get_mut(id).ok_or("Unknown Chart identity")?;
        if epoch == 0 || slot.epoch != epoch {
            return Err("Stale Chart stream generation");
        }
        Ok(slot)
    }
    /// Exact selected document, generation, pending review/dispatch and sent
    /// ledgers, all borrowed from the sole participant. `ready` is a local
    /// coherence gate only, never lease/authentication or a save permission.
    pub fn editor_view<'a>(
        &'a self,
        id: &str,
        epoch: u64,
        feed: &'a Feed,
    ) -> Result<SlotEditView<'a>, &'static str> {
        let slot = self.slots.get(id).ok_or("Unknown Chart identity")?;
        if epoch == 0 || slot.epoch != epoch {
            return Err("Stale Chart stream generation");
        }
        let current = feed.document.as_ref().is_some_and(|doc| doc.id == id)
            && Self::observation_matches(slot, feed);
        Ok(SlotEditView {
            feed,
            epoch,
            current,
            ready: current
                && slot.failure.is_none()
                && self.prepared.is_none()
                && !slot
                    .pending
                    .as_ref()
                    .is_some_and(|p| matches!(p.phase, EditPhase::Sent(_))),
            pending: slot.pending.as_ref().map(|p| PendingEditView {
                intent: &p.intent,
                sent: matches!(p.phase, EditPhase::Sent(_)),
            }),
            completed: slot.completed.as_ref(),
            failure: slot.failure.as_deref(),
            local_uncommitted: slot.local_uncommitted,
            sent_drawings: &slot.sent_drawings,
            sent_stored: &slot.sent_stored,
        })
    }
    /// New stream generation retires old authority; unresolved dispatched work
    /// survives as a failure, not an automatic replay. A fresh confirmed open
    /// must be observed, including for a chart with the same revision.
    pub fn open(&mut self, id: &str, epoch: u64) -> Result<(), &'static str> {
        let slot = self.slots.get_mut(id).ok_or("Unknown Chart identity")?;
        if epoch <= slot.epoch || epoch == 0 {
            return Err("Stale Chart stream generation");
        }
        slot.retire_pending();
        slot.observation = None;
        slot.epoch = epoch;
        self.prepared = None;
        Ok(())
    }
    pub fn fail(&mut self, id: &str, epoch: u64, message: &str) -> Result<(), &'static str> {
        let slot = self.slot(id, epoch)?;
        slot.retire_pending();
        slot.observation = None;
        if slot.failure.is_none() {
            slot.failure = Some(message.to_owned());
        }
        self.prepared = None;
        Ok(())
    }
    /// An explicit disconnected-generation signal; never keep a stale revision
    /// available for Save. Caller decides when to open a newer generation.
    pub fn disconnected(&mut self, id: &str, epoch: u64) -> Result<(), &'static str> {
        let slot = self.slot(id, epoch)?;
        slot.retire_pending();
        slot.observation = None;
        self.prepared = None;
        Ok(())
    }
    pub fn local_uncommitted(
        &mut self,
        id: &str,
        epoch: u64,
        dirty: bool,
    ) -> Result<(), &'static str> {
        self.slot(id, epoch)?.local_uncommitted = dirty;
        if dirty {
            self.prepared = None;
        }
        Ok(())
    }
    /// Consume a current canonical Chart feed, not an HTTP response or saved
    /// snapshot. Strict scope and monotonic revision. Unresolved failures are
    /// sticky: a later ordinary frame cannot magically settle failed edits.
    pub fn observe(&mut self, id: &str, epoch: u64, feed: &Feed) -> Result<(), &'static str> {
        let baseline = self.saved.revision(id).ok_or("Unknown Chart identity")?;
        let slot = self.slot(id, epoch)?;
        let validated = (|| {
            let doc = feed
                .document
                .as_ref()
                .filter(|d| d.id == id)
                .ok_or("Wrong Chart document")?;
            let rev = feed
                .revision
                .filter(|r| *r >= baseline && *r < MAX_REV)
                .ok_or("Invalid Chart revision")?;
            let group = feed
                .drawing_group
                .as_deref()
                .filter(|v| id_ok(v))
                .ok_or("Missing drawing group")?;
            if !feed.presentation_current()
                || feed.partial
                || !feed.complete_window()
                || feed.replay
            {
                return Err("Chart presentation not complete/live");
            }
            if slot
                .last_verified
                .as_ref()
                .is_some_and(|old| old.revision > rev)
            {
                return Err("Stale Chart revision");
            }
            let records = doc
                .drawings
                .get(group)
                .cloned()
                .unwrap_or_else(|| json!([]));
            if !records.is_array() {
                return Err("Invalid drawing group");
            }
            let next = Observation {
                revision: rev,
                group: group.into(),
                records,
            };
            if slot
                .last_verified
                .as_ref()
                .is_some_and(|old| old.revision == rev && old != &next)
            {
                return Err("Same revision has a different drawing document");
            }
            Ok(next)
        })();
        let current = match validated {
            Ok(value) => value,
            Err(e) => {
                slot.observation = None;
                self.prepared = None;
                return Err(e);
            }
        };
        let rev = current.revision;
        let group = current.group.clone();
        let changed = slot.observation.as_ref() != Some(&current);
        slot.last_verified = Some(current.clone());
        slot.observation = Some(current);
        if let Some(p) = slot.pending.as_ref() {
            match &p.phase {
                EditPhase::Reviewed
                    if rev != p.intent.expectation.revision()
                        || group != p.intent.expectation.group() =>
                {
                    slot.pending = None;
                }
                EditPhase::Sent(sent) => {
                    let outcome = sent.reconcile(feed);
                    if outcome.terminal() {
                        slot.finish(outcome);
                        // Only the owning editor may clear its exact local draft.
                    }
                }
                _ => {}
            }
        }
        if changed {
            self.prepared = None;
        }
        Ok(())
    }
    fn observation_matches(slot: &Slot, feed: &Feed) -> bool {
        slot.observation.as_ref().is_some_and(|o| {
            feed.presentation_current()
                && !feed.partial
                && feed.complete_window()
                && !feed.replay
                && feed.revision == Some(o.revision)
                && feed.drawing_group.as_deref() == Some(o.group.as_str())
                && feed.document.as_ref().is_some_and(|d| {
                    d.drawings
                        .get(&o.group)
                        .cloned()
                        .unwrap_or_else(|| json!([]))
                        == o.records
                })
        })
    }
    fn stage(
        &mut self,
        expectation: DrawingReview,
        epoch: u64,
        feed: &Feed,
    ) -> Result<EditIntent, &'static str> {
        if self.prepared.is_some() {
            return Err("Panel save capture frozen");
        }
        let id = expectation.chart_id().to_owned();
        let slot = self.slot(&id, epoch)?;
        if slot.failure.is_some()
            || slot.pending.is_some()
            || slot.was_sent(&expectation)
            || !Self::observation_matches(slot, feed)
            || !slot.observation.as_ref().is_some_and(|o| {
                Some(o.revision) == feed.revision
                    && o.group == expectation.group()
                    && o.revision == expectation.revision()
            })
        {
            return Err("Chart not settled or exact review stale");
        }
        let intent = EditIntent {
            binding: self.binding.clone(),
            epoch,
            sequence: self.next_seq()?,
            expectation,
        };
        self.slots.get_mut(&id).unwrap().pending = Some(PendingEdit {
            intent: intent.clone(),
            phase: EditPhase::Reviewed,
        });
        Ok(intent)
    }
    /// Stage only a genuine existing shared Chart drawing review. No arbitrary
    /// generic Host action accepted from the embedding.
    pub fn stage_add(
        &mut self,
        epoch: u64,
        chart: &Chart,
        feed: &Feed,
        draft: Draft,
    ) -> Result<EditIntent, &'static str> {
        if !draft.matches_current(chart, feed) {
            return Err("Stale local drawing review");
        }
        self.stage(DrawingReview::Add(draft), epoch, feed)
    }
    pub fn stage_stored(
        &mut self,
        epoch: u64,
        feed: &Feed,
        draft: StoredDraft,
    ) -> Result<EditIntent, &'static str> {
        if !draft.matches_current(feed) {
            return Err("Stale stored drawing review");
        }
        self.stage(DrawingReview::Stored(draft), epoch, feed)
    }
    /// Explicit confirmation before transport queueing. Revalidate exact
    /// current feed and local drawing geometry. Return one fixed typed action;
    /// the owner must report any failure to queue it as unresolved. Replays
    /// cannot obtain another action for the same intent.
    pub fn confirm_dispatch(
        &mut self,
        intent: &EditIntent,
        feed: &Feed,
        chart: Option<&Chart>,
    ) -> Result<Action, &'static str> {
        if intent.binding != self.binding || self.prepared.is_some() {
            return Err("Wrong panel generation or frozen capture");
        }
        let current = match &intent.expectation {
            DrawingReview::Add(d) => chart.is_some_and(|c| d.matches_current(c, feed)),
            DrawingReview::Stored(d) => d.matches_current(feed),
        };
        if !current {
            return Err("Review changed before confirmation");
        }
        let slot = self.slot(intent.chart_id(), intent.epoch)?;
        if slot.failure.is_some()
            || slot.was_sent(&intent.expectation)
            || !Self::observation_matches(slot, feed)
            || !slot.observation.as_ref().is_some_and(|o| {
                o.revision == intent.expectation.revision() && o.group == intent.expectation.group()
            })
        {
            return Err("Chart no longer settled at reviewed revision");
        }
        let pending = slot
            .pending
            .as_mut()
            .filter(|p| &p.intent == intent && p.phase == EditPhase::Reviewed)
            .ok_or("Unmatched or already dispatched intent")?;
        pending.phase = EditPhase::Sent(SentDrawing::new(intent.expectation.clone()));
        slot.record_sent(&intent.expectation);
        Ok(intent.action())
    }
    pub fn cancel_review(&mut self, intent: &EditIntent) -> Result<(), &'static str> {
        if intent.binding != self.binding {
            return Err("Wrong panel generation");
        }
        let slot = self.slot(intent.chart_id(), intent.epoch)?;
        if !slot
            .pending
            .as_ref()
            .is_some_and(|p| &p.intent == intent && p.phase == EditPhase::Reviewed)
        {
            return Err("Cannot cancel dispatched intent");
        }
        slot.pending = None;
        Ok(())
    }
    /// Explicitly stop tracking only the exact already dispatched intent.
    /// It remains an unresolved sticky failure and sent ledger entry. Late
    /// ACKs, reconnect, or a matching observation cannot turn it into a
    /// successful save or permit a retry.
    pub fn stop_tracking(&mut self, intent: &EditIntent) -> Result<(), &'static str> {
        if intent.binding != self.binding {
            return Err("Wrong panel generation");
        }
        let slot = self.slot(intent.chart_id(), intent.epoch)?;
        if !slot
            .pending
            .as_ref()
            .is_some_and(|p| &p.intent == intent && matches!(p.phase, EditPhase::Sent(_)))
        {
            return Err("Cannot stop tracking undispatched or unmatched intent");
        }
        slot.finish(DrawingOutcome::OutcomeUnknown);
        self.prepared = None;
        Ok(())
    }
    /// An actual Host response is not an authoritative stream frame. Match
    /// exact typed action and new document revision/group, then await that
    /// document from Feed. Errors/malformed replies fail closed without retry.
    pub fn acknowledge(
        &mut self,
        intent: &EditIntent,
        action: &Action,
        result: Result<&Value, &str>,
        status: Option<u16>,
    ) -> Result<(), &'static str> {
        if intent.binding != self.binding || action != &intent.action() {
            return Err("Wrong edit response scope");
        }
        let slot = self.slot(intent.chart_id(), intent.epoch)?;
        let pending = slot
            .pending
            .as_mut()
            .filter(|p| &p.intent == intent)
            .ok_or("Unmatched response")?;
        let EditPhase::Sent(sent) = &mut pending.phase else {
            return Err("Unmatched response");
        };
        if !sent.acknowledge(action, result, status) {
            return Err("Unmatched or repeated response");
        }
        // Without current feed, only known terminal transport failures settle
        // here. ACK success is deliberately insufficient; observe() follows.
        let outcome = sent.reconcile(&Feed::default());
        if outcome.terminal() {
            slot.finish(outcome);
            Err("Edit response unresolved")
        } else {
            Ok(())
        }
    }
    /// Status for original prepareSave-style gathering (wait for opens and
    /// queued commits; propagate latest unresolved error). No blind writes.
    pub fn settle(&self) -> Settle {
        let mut waiting = Vec::new();
        let mut blocked = Vec::new();
        for (id, slot) in &self.slots {
            if let Some(e) = &slot.failure {
                blocked.push(format!("{id}: {e}"));
            } else if slot
                .pending
                .as_ref()
                .is_some_and(|p| p.phase != EditPhase::Reviewed)
            {
                waiting.push(id.clone());
            } else if slot.pending.is_some() || slot.local_uncommitted {
                blocked.push(format!("{id}: unconfirmed or uncommitted local edit"));
            } else if slot.observation.is_none() {
                waiting.push(id.clone());
            }
        }
        if !blocked.is_empty() {
            Settle::Blocked(blocked)
        } else if !waiting.is_empty() {
            Settle::Waiting(waiting)
        } else {
            Settle::Ready
        }
    }
    /// Capture requires complete current inventory with no fallback to saved
    /// revisions. Pending reviews/opens/commits and dirty local geometry block.
    fn snapshot(
        &self,
        operation: &SaveOperation,
        sequence: u64,
    ) -> Result<PreparedPanel, &'static str> {
        if operation.binding != self.binding
            || !id_ok(&operation.id)
            || operation.expected_workspace_revision != self.workspace_revision
        {
            return Err("Wrong or stale workspace operation");
        }
        if self.settle() != Settle::Ready {
            return Err("Chart panel has not settled");
        }
        let observations = self
            .slots
            .iter()
            .map(|(id, s)| (id.clone(), (s.epoch, s.observation.clone().unwrap())))
            .collect::<BTreeMap<_, _>>();
        let revisions = observations
            .iter()
            .map(|(id, (_, o))| (id.clone(), o.revision))
            .collect();
        let state = self.saved.capture(&revisions)?;
        let digest = digest(state.value());
        Ok(PreparedPanel {
            operation: operation.clone(),
            sequence,
            state,
            observations,
            digest,
        })
    }
    pub fn prepare_save(
        &mut self,
        operation: SaveOperation,
    ) -> Result<PreparedPanel, &'static str> {
        if self.prepared.is_some() {
            return Err("Another panel capture pending");
        }
        let sequence = self.next_seq()?;
        let prepared = self.snapshot(&operation, sequence)?;
        self.prepared = Some(prepared.clone());
        Ok(prepared)
    }
    /// Revalidate exact current generations/revisions just before Shell's
    /// independent transaction admission. A stale capture is never returned.
    pub fn capture(&self, prepared: &PreparedPanel) -> Result<&PanelState, &'static str> {
        let current = self
            .prepared
            .as_ref()
            .filter(|p| *p == prepared)
            .ok_or("Capture invalidated or wrong operation")?;
        if self.snapshot(&prepared.operation, prepared.sequence)? != *prepared {
            return Err("Capture became stale");
        }
        Ok(&current.state)
    }
    /// Accept only a coordinator's independently verified exact commit receipt.
    /// Local baseline update only, no on-disk write, no module /charts/save and
    /// no cross-store rollback claim. Replays and stale/rebound receipts fail.
    pub fn on_verified_saved(
        &mut self,
        prepared: &PreparedPanel,
        receipt: &VerifiedCommitReceipt,
    ) -> Result<(), &'static str> {
        let state = self.capture(prepared)?.clone();
        if receipt.operation != prepared.operation
            || receipt.capture_sequence != prepared.sequence
            || receipt.panel_digest != prepared.digest
            || receipt.persisted_panel_state != *state.value()
            || receipt.workspace_revision.as_str().is_none()
            || (self.workspace_revision == receipt.workspace_revision && self.saved != state)
        {
            return Err("Wrong or stale verified receipt");
        }
        self.saved = state;
        self.workspace_revision = receipt.workspace_revision.clone();
        self.prepared = None;
        Ok(())
    }
    /// Abort only the local capture; preserve the unsaved observed revisions.
    /// Host is responsible for any durable transaction rollback.
    pub fn cancel_save(&mut self, prepared: &PreparedPanel) -> Result<(), &'static str> {
        if self.prepared.as_ref() != Some(prepared) {
            return Err("Wrong or stale capture");
        }
        self.prepared = None;
        Ok(())
    }
    pub fn dirty(&self) -> bool {
        self.slots.iter().any(|(id, s)| {
            s.local_uncommitted
                || s.pending.is_some()
                || s.failure.is_some()
                || s.observation.is_none()
                || s.observation
                    .as_ref()
                    .is_some_and(|o| self.saved.revision(id) != Some(o.revision))
        })
    }
}
