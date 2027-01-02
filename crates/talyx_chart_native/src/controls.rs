//! Explicit opt-in controls for the existing Chart document/window. Only fixed loopback
//! Chart navigation/replay, scoped drawing mutations and a typed single-price
//! alert update with a complete revision-guarded spec. Never orders or workspace save.
use crate::transport::chart_url;
use serde_json::{Value, json};
use std::{
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::Duration,
};
use url::Url;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    ReadIndicatorCatalog(u64),
    CommitIndicator(crate::indicator_editor::Review),
    CommitChartConfiguration(crate::chart_configuration::Review),
    Older {
        bars: usize,
    },
    Newer {
        bars: usize,
    },
    JumpLatest,
    View {
        left: i64,
        right: i64,
    },
    ViewLatest {
        bars: usize,
    },
    ReplayStart {
        at: i64,
    },
    ReplayStep {
        bars: usize,
    },
    ReplayStop,
    AddDrawing {
        base_revision: u64,
        record: Value,
    },
    UpdateDrawingAnchors {
        base_revision: u64,
        id: String,
        points: Value,
    },
    UpdateAlertPrice(crate::workspace_alerts::AlertPriceUpdate),
    CreateAlert(crate::workspace_alerts::AlertCreate),
    SetAlertState(crate::workspace_alerts::AlertStateUpdate),
    ReadAlertLog(crate::alert_history::AlertLogRequest),
    DeleteDrawing {
        base_revision: u64,
        id: String,
    },
}
impl Action {
    fn request(&self, chart: &str) -> (&'static str, Value) {
        match *self {
            Self::ReadIndicatorCatalog(_) => ("indicators/catalog", json!({})),
            Self::CommitIndicator(ref review) => ("charts/commit", review.request()),
            Self::CommitChartConfiguration(ref review) => ("charts/commit", review.request()),
            Self::UpdateAlertPrice(ref update) => ("alerts/update", update.request()),
            Self::CreateAlert(ref create) => ("alerts/create", create.request()),
            Self::SetAlertState(ref update) => ("alerts/state", update.request()),
            Self::ReadAlertLog(ref query) => ("alerts/log", query.request()),
            Self::Older { bars } => (
                "charts/backfill",
                json!({"chartId":chart,"bars":bars.clamp(1,50000),"direction":"backward"}),
            ),
            Self::Newer { bars } => (
                "charts/backfill",
                json!({"chartId":chart,"bars":bars.clamp(1,50000),"direction":"forward"}),
            ),
            Self::JumpLatest => ("charts/jump-latest", json!({"chartId":chart})),
            Self::View { left, right } => (
                "charts/view",
                json!({"chartId":chart,"left":left,"right":right}),
            ),
            Self::ViewLatest { bars } => (
                "charts/view",
                json!({"chartId":chart,"bars":bars.clamp(1,50000)}),
            ),
            Self::ReplayStart { at } => (
                "replay/start",
                json!({"chartId":chart,"at":at,"syncChartIds":[]}),
            ),
            Self::ReplayStep { bars } => (
                "replay/step",
                json!({"chartId":chart,"bars":bars.clamp(1,1000),"syncChartIds":[]}),
            ),
            Self::ReplayStop => ("replay/stop", json!({"chartId":chart,"syncChartIds":[]})),
            Self::UpdateDrawingAnchors {
                base_revision,
                ref id,
                ref points,
            } => (
                "charts/commit",
                json!({"chartId":chart,"baseRevision":base_revision,
                    "commands":[{"type":"drawing.update","id":id,"patch":{"points":points}}],"syncChartIds":[]}),
            ),
            Self::DeleteDrawing {
                base_revision,
                ref id,
            } => (
                "charts/commit",
                json!({"chartId":chart,"baseRevision":base_revision,
                    "commands":[{"type":"drawing.delete","id":id}],"syncChartIds":[]}),
            ),
            Self::AddDrawing {
                base_revision,
                ref record,
            } => (
                "charts/commit",
                json!({"chartId":chart,"baseRevision":base_revision,
                    "commands":[{"type":"drawing.add","value":record}],"syncChartIds":[]}),
            ),
        }
    }
    pub fn is_view(&self) -> bool {
        matches!(self, Self::View { .. } | Self::ViewLatest { .. })
    }
}

pub struct Response {
    pub action: Action,
    pub result: Result<Value, String>,
    /// Known HTTP status, independent of body decoding or transport loss.
    pub http_status: Option<u16>,
}

pub struct Controls {
    tx: SyncSender<Action>,
    rx: Receiver<Response>,
    pub pending: bool,
    chart_id: String,
}
impl Controls {
    pub fn new(
        origin: &str,
        workspace: &str,
        chart: &str,
        session: &str,
    ) -> Result<Self, &'static str> {
        // Share the websocket origin validation: no arbitrary URL, credentials, redirects or proxies.
        let mut base = chart_url(origin, workspace, chart, session)?;
        base.set_query(None);
        base.set_path("/m/chart/");
        base.set_scheme("http").map_err(|_| "Invalid origin")?;
        let chart_id = chart.to_owned();
        let (workspace, chart, session) =
            (workspace.to_owned(), chart.to_owned(), session.to_owned());
        let (action_tx, action_rx) = mpsc::sync_channel(1);
        let (result_tx, result_rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let agent = ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(60)))
                .http_status_as_error(false)
                .build()
                .new_agent();
            while let Ok(action) = action_rx.recv() {
                let action: Action = action;
                let (route, body) = action.request(&chart);
                let (result, http_status) = post(&agent, &base, route, &workspace, &session, body);
                if result_tx
                    .send(Response {
                        action,
                        result,
                        http_status,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            tx: action_tx,
            rx: result_rx,
            pending: false,
            chart_id,
        })
    }
    pub fn send(&mut self, action: Action) -> bool {
        if self.pending
            || matches!(&action, Action::CommitIndicator(review) if review.chart_id()!=self.chart_id)
            || matches!(&action, Action::CommitChartConfiguration(review) if review.chart_id()!=self.chart_id)
        {
            return false;
        }
        if self.tx.try_send(action).is_err() {
            return false;
        }
        self.pending = true;
        true
    }
    pub fn poll(&mut self) -> Option<Response> {
        let response = self.rx.try_recv().ok()?;
        self.pending = false;
        Some(response)
    }
}
fn post(
    agent: &ureq::Agent,
    base: &Url,
    route: &str,
    workspace: &str,
    session: &str,
    body: Value,
) -> (Result<Value, String>, Option<u16>) {
    let Ok(address) = base.join(route) else {
        return (Err("Invalid chart action route".into()), None);
    };
    let Ok(mut response) = agent
        .post(address.as_str())
        .header("x-talyx-workspace", workspace)
        .header("x-talyx-session", session)
        .send_json(&body)
    else {
        return (
            Err("Chart Host request failed; its outcome may be unknown".into()),
            None,
        );
    };
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return (
            Err(format!(
                "Chart Host rejected action (HTTP {status}); no automatic retry"
            )),
            Some(status),
        );
    }
    let result = if route == "alerts/log" {
        response
            .body_mut()
            .with_config()
            .limit(crate::alert_history::MAX_HISTORY_RESPONSE_BYTES)
            .read_json()
    } else if route == "indicators/catalog" {
        response
            .body_mut()
            .with_config()
            .limit(crate::indicator_editor::MAX_CATALOG_BYTES)
            .read_json()
    } else {
        response.body_mut().read_json()
    }
    .map_err(|_| "Chart Host returned an unreadable response".into());
    (result, Some(status))
}
