//! Read-only saved participant inventory for the outer workspace coordinator.
//! A parsed, persisted Chart panel is NOT a mounted editor participant. No
//! participant is constructed, flushed, adopted, committed or given authority.
use crate::{
    bridge::ChartRevision,
    model::{Catalog, NativeWorkspace, PanelInfo},
};
use std::collections::{BTreeMap, HashSet};
use talyx_chart_native::panel_participant::PanelState;

/// The Shell owns envelope identity/version; Chart owns inner PanelState
/// parsing and complete per-chart revision inventory. Keep the opaque value.
pub(crate) fn chart_panel_state(panel: &PanelInfo) -> Result<PanelState, String> {
    let envelope = &panel.opaque_state;
    if panel.kind != "module:chart"
        || envelope["panelType"] != "chart.main"
        || ["linkageVersion", "stateVersion"]
            .iter()
            .any(|key| envelope.get(*key).is_some_and(|v| v.as_u64() != Some(1)))
    {
        return Err("Unrecognized or unflushed Chart panel envelope".into());
    }
    PanelState::parse(envelope["state"].clone()).map_err(str::to_owned)
}

#[derive(Debug)]
pub(crate) struct ParticipantRow {
    pub panel: String,
    pub module: String,
    pub detail: String,
}
#[derive(Debug)]
pub(crate) struct WorkspaceInventory {
    pub rows: Vec<ParticipantRow>,
    pub blockers: Vec<String>,
    /// Exact globally disjoint saved inventory, only when every panel is
    /// understood. This authorizes a read-only Host inventory comparison ONLY.
    pub expected: Option<Vec<ChartRevision>>,
}
impl WorkspaceInventory {
    pub fn inspect(workspace: &NativeWorkspace, catalog: &Catalog) -> Self {
        let mut blockers = Vec::new();
        let mut rows = Vec::new();
        let mut panels = HashSet::new();
        let mut charts = BTreeMap::new();
        if !workspace.saved
            || workspace.info.is_none()
            || workspace.loaded_boot != catalog.boot_id
            || workspace.dock_error.is_some()
            || workspace.dock.is_none()
            || workspace.panels.is_empty()
        {
            blockers.push("Exact saved layout and Host generation required".into());
        }
        for panel in &workspace.panels {
            let module = panel.module();
            let detail = if panel.id.is_empty() || !panels.insert(panel.id.clone()) {
                blockers.push(format!("Missing or duplicate panel ID: {}", panel.id));
                "Panel identity ambiguous".into()
            } else if panel.kind != "module:chart" {
                blockers.push(format!("{}: no verified native save participant", panel.id));
                "No native save participant adapter · unsupported".into()
            } else {
                match chart_panel_state(panel) {
                    Err(error) => {
                        blockers.push(format!("{}: {error}", panel.id));
                        error
                    }
                    Ok(state) => {
                        for id in state.chart_ids() {
                            if charts
                                .insert(id.clone(), state.revision(id).expect("parsed revision"))
                                .is_some()
                            {
                                blockers.push(format!("Duplicate Chart ownership: {id}"));
                            }
                        }
                        let official = catalog.modules.iter().any(|m| {
                            m.id == "chart"
                                && m.source == "official"
                                && m.enabled
                                && m.state == "ready"
                                && m.pid.is_some()
                                && !m.digest.is_empty()
                                && m.manifest.panels.contains_key("main")
                        });
                        if !official {
                            blockers
                                .push(format!("{}: official Chart worker not verified", panel.id));
                        }
                        format!(
                            "{} complete saved Chart revision(s) · editor not mounted",
                            state.chart_ids().len()
                        )
                    }
                }
            };
            rows.push(ParticipantRow {
                panel: panel.id.clone(),
                module: module.into(),
                detail,
            });
        }
        if !(1..=8).contains(&charts.len()) {
            blockers
                .push("Complete workspace Chart inventory must contain 1–8 distinct Charts".into());
        }
        let expected = blockers.is_empty().then(|| {
            charts
                .into_iter()
                .map(|(chart_id, revision)| ChartRevision { chart_id, revision })
                .collect()
        });
        Self {
            rows,
            blockers,
            expected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LoadedWorkspace, Module};
    use serde_json::json;
    fn fixture() -> (NativeWorkspace, Catalog) {
        let mut loaded:LoadedWorkspace=serde_json::from_value(json!({"snapshotId":"s","workspaceId":"w","name":"inventory","savedAt":"","revision":"hash",
            "summary":null,"workspace":{"version":6,"activePanelId":"p1","panels":[
            {"id":"p1","kind":"module:chart","state":{"panelType":"chart.main","state":{"version":1,"layout":{"charts":["a"],"active":"a"},"revisions":{"a":2},"opaque":[null,7]}}},
            {"id":"p2","kind":"module:chart","state":{"panelType":"chart.main","state":{"version":1,"layout":{"charts":["b"],"active":"b"},"revisions":{"b":3}}}}],
            "layout":{"grid":{"root":{"type":"branch","data":[{"type":"leaf","data":{"id":"g","views":["p1","p2"],"activeView":"p1"}}]},"width":1000,"height":1000,"orientation":"HORIZONTAL"},
            "panels":{"p1":{"id":"p1","contentComponent":"module"},"p2":{"id":"p2","contentComponent":"module"}}}}})).unwrap();
        loaded.boot_id = "boot".into();
        let workspace = NativeWorkspace::from_loaded(loaded).unwrap();
        let chart:Module=serde_json::from_value(json!({"id":"chart","name":"Chart","version":"1","description":"","source":"official","enabled":true,"state":"ready","problem":null,"pid":7,"digest":"d","manifest":{"panels":{"main":{"launcher":true}}}})).unwrap();
        (
            workspace,
            Catalog {
                boot_id: "boot".into(),
                modules: vec![chart],
                ..Default::default()
            },
        )
    }
    #[test]
    fn global_inventory_rejects_unsupported_duplicate_or_unverified_participants() {
        let (mut w, mut catalog) = fixture();
        let opaque = w.panels[0].opaque_state.clone();
        let valid = WorkspaceInventory::inspect(&w, &catalog);
        assert_eq!(
            valid.expected.unwrap(),
            vec![
                ChartRevision {
                    chart_id: "a".into(),
                    revision: 2
                },
                ChartRevision {
                    chart_id: "b".into(),
                    revision: 3
                }
            ]
        );
        assert_eq!(w.panels[0].opaque_state, opaque);
        let original = w.panels[1].clone();
        w.panels[1].opaque_state = w.panels[0].opaque_state.clone();
        assert!(WorkspaceInventory::inspect(&w, &catalog).expected.is_none());
        w.panels[1] = original.clone();
        w.panels[1].kind = "module:market".into();
        assert!(WorkspaceInventory::inspect(&w, &catalog).expected.is_none());
        w.panels[1] = original;
        catalog.modules[0].pid = None;
        assert!(WorkspaceInventory::inspect(&w, &catalog).expected.is_none());
    }
}
