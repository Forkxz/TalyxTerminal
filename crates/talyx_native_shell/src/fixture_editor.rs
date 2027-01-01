//! Feature-only actual disposable native editor transport. No default Shell
//! route or broad RPC; actual eframe owner + one pipe ticket + one typed action.
use super::*;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use talyx_chart_native::{
    controls::Action,
    panel_participant::{
        EditIntent, PanelBinding, PanelState, PreparedPanel, VerifiedCommitReceipt,
        WorkspaceRevision,
    },
    wire::{self, Frame},
};

pub struct Launch {
    pub endpoint: Endpoint,
    pub snapshot: String,
    pub drawing: String,
    pub ticket: String,
}
#[derive(Clone, Debug)]
pub struct SlotScope {
    pub chart: String,
    pub revision: u64,
    pub epoch: u64,
}
#[derive(Clone, Debug)]
pub struct MarketReady {
    pub panel: String,
    pub state: Value,
    pub data: Value,
    pub inventory_digest: String,
}
pub fn digest(value: &Value) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(value).expect("JSON value"))
    )
}
pub fn market_state(value: &Value) -> bool {
    value.as_object().is_some_and(|map| map.len() == 7)
        && matches!(value["area"].as_str(), Some("data" | "watchlists"))
        && value["data"] == "sources"
        && matches!(
            value["market"].as_str(),
            Some("global" | "a-shares" | "us" | "hk" | "tw" | "crypto")
        )
        && matches!(
            value["page"].as_str(),
            Some("overview" | "sectors" | "dragon-tiger")
        )
        && matches!(
            value["list"].as_str(),
            Some("mine" | "limit" | "yest" | "margin")
        )
        && matches!(
            value["mode"].as_str(),
            Some("conditions" | "formula" | "script")
        )
        && matches!(value["getTab"].as_str(), Some("history" | "live"))
}
pub struct Ready {
    pub binding: PanelBinding,
    pub panel: PanelState,
    pub revision: WorkspaceRevision,
    pub chart: String,
    pub slots: Vec<SlotScope>,
    pub market: Option<MarketReady>,
}
pub enum Event {
    Ready(Box<Ready>),
    Frame(Box<Frame>),
    SlotFrame(SlotScope, Box<Frame>),
    Ack(EditIntent, Action, Value),
    SaveResult(
        Box<PreparedPanel>,
        Option<Box<VerifiedCommitReceipt>>,
        String,
    ),
    Failed(String),
}
pub struct Request {
    pub intent: EditIntent,
    pub action: Action,
}
pub enum Command {
    Edit(Request),
    Save(Box<PreparedPanel>, Option<Value>),
}
pub struct EditorWorker {
    pub rx: mpsc::Receiver<Event>,
    pub tx: mpsc::SyncSender<Command>,
    heartbeat: Arc<Mutex<Option<Instant>>>,
}
impl EditorWorker {
    /// Call only from the real native App::ui presentation callback.
    pub fn presented(&self) {
        if let Ok(mut time) = self.heartbeat.lock() {
            *time = Some(Instant::now());
        }
    }
    pub fn start(launch: Launch) -> Self {
        Self::start_inner(launch, false, false, false)
    }
    pub fn start_multi(launch: Launch) -> Self {
        Self::start_inner(launch, true, false, false)
    }
    pub fn start_save_fixture(launch: Launch) -> Self {
        Self::start_inner(launch, true, true, false)
    }
    pub fn start_mixed_save_fixture(launch: Launch) -> Self {
        Self::start_inner(launch, true, true, true)
    }
    fn start_inner(launch: Launch, multi: bool, save_fixture: bool, mixed: bool) -> Self {
        let (tx, requests) = mpsc::sync_channel(1);
        let (events, rx) = mpsc::sync_channel(128);
        let heartbeat = Arc::new(Mutex::new(Some(Instant::now())));
        let live = heartbeat.clone();
        thread::spawn(move || {
            if let Err(error) = run(
                launch,
                requests,
                &events,
                multi,
                save_fixture,
                mixed,
                &|| {
                    live.lock()
                        .ok()
                        .and_then(|t| *t)
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(4))
                },
            ) {
                let _ = events.try_send(Event::Failed(error));
            }
        });
        Self { rx, tx, heartbeat }
    }
}
impl Drop for EditorWorker {
    fn drop(&mut self) {
        if let Ok(mut time) = self.heartbeat.lock() {
            *time = None;
        }
    }
}
fn run(
    launch: Launch,
    requests: mpsc::Receiver<Command>,
    events: &mpsc::SyncSender<Event>,
    multi: bool,
    save_fixture: bool,
    mixed: bool,
    live: &impl Fn() -> bool,
) -> Result<(), String> {
    let Launch {
        endpoint,
        snapshot,
        drawing,
        ticket,
    } = launch;
    if !live() || ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Explicit disposable editor pipe ticket required".into());
    }
    let mut bridge = endpoint.connect()?;
    let loaded = bridge.load(&snapshot)?;
    let (panel, market_panel) = match loaded.workspace.panels.as_slice() {
        [panel] if !mixed => (panel, None),
        [panel, market]
            if mixed
                && market.kind == "module:market"
                && market.opaque_state["panelType"] == "market.main"
                && market_state(&market.opaque_state["state"])
                && panel.id != market.id =>
        {
            (panel, Some(market))
        }
        _ => return Err("Exact ordered existing Chart/Market panel inventory required".into()),
    };
    let state = crate::participant_inventory::chart_panel_state(panel)?;
    if state.chart_ids().len() != if multi { 2 } else { 1 } {
        return Err("Exact fixture Chart inventory required".into());
    }
    let slots = state
        .chart_ids()
        .iter()
        .enumerate()
        .map(|(index, chart)| {
            Ok(SlotScope {
                chart: chart.clone(),
                revision: state.revision(chart).ok_or("Missing saved revision")?,
                epoch: index as u64 + 1,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let chart = slots[0].chart.clone();
    let base = slots[0].revision;
    let revision = WorkspaceRevision::parse(Some(&loaded.info.revision)).map_err(str::to_owned)?;
    let panel_id = panel.id.clone();
    drop(bridge);
    let mut owner = endpoint.native_window_owner(&loaded.info)?;
    owner.check()?;
    let module = owner._bridge.module_record("chart")?.module;
    let pid = module.pid.ok_or("Official worker unavailable")?;
    let tcp = TcpStream::connect_timeout(&endpoint.socket, Duration::from_secs(4))
        .map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_secs(8)))
        .map_err(|e| e.to_string())?;
    tcp.set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    let mut url = endpoint.url.clone();
    url.set_path("/ws/native-chart-editor-fixture");
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|e| e.to_string())?;
    request.headers_mut().insert(
        "x-talyx-session",
        owner
            ._bridge
            .stamp
            .session_id
            .parse()
            .map_err(|_| "Invalid bridge session")?,
    );
    let (mut socket, _) = tungstenite::client(request, tcp).map_err(|e| e.to_string())?;
    let mut scope = json!({"workspace":loaded.info.workspace_id,"snapshot":snapshot,"snapshotRevision":loaded.info.revision,
        "boot":owner._bridge.stamp.boot_id,"pid":pid,"workerDigest":module.digest,"owner":owner.generation,"panel":panel_id,
        "chart":chart,"baseRevision":base,"drawing":drawing,"epoch":1});
    if multi {
        scope["slots"] = json!(
            slots
                .iter()
                .map(|s| json!({"chart":s.chart,"revision":s.revision,"epoch":s.epoch}))
                .collect::<Vec<_>>()
        );
    }
    if save_fixture {
        scope["saveFixture"] = json!(true);
    }
    if let Some(m) = market_panel {
        let module = owner._bridge.module_record("market")?.module;
        if module.source != "official"
            || !module.enabled
            || module.state != "ready"
            || module.digest.is_empty()
        {
            return Err("Exact original Market worker unavailable".into());
        }
        scope["market"] = json!({"panel":m.id,"pid":module.pid.ok_or("Market worker unavailable")?,
            "digest":module.digest,"stateDigest":digest(&m.opaque_state["state"])});
    }
    let mut hello = scope.clone();
    hello["ticket"] = json!(ticket);
    socket
        .send(Message::Text(hello.to_string().into()))
        .map_err(|_| "Editor claim failed")?;
    drop(hello);
    let value: Value = serde_json::from_str(
        socket
            .read()
            .map_err(|_| "Editor claim refused")?
            .to_text()
            .map_err(|_| "Invalid editor acknowledgement")?,
    )
    .map_err(|_| "Invalid editor acknowledgement")?;
    for key in ["writer", "module"] {
        let id = value["scope"][key]
            .as_str()
            .ok_or("Editor generation missing")?;
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid editor generation".into());
        }
        scope[key] = json!(id);
    }
    if mixed {
        let d = value["scope"]["market"]["inventoryDigest"]
            .as_str()
            .ok_or("Missing Market inventory digest")?;
        if d.len() != 64 || !d.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid Market inventory digest".into());
        }
        scope["market"]["inventoryDigest"] = json!(d);
    }
    if value
        != json!({"kind":"ready","scope":scope,"editorAuthorized":true,"workspaceSaveAuthorized":false})
    {
        return Err("Exact disposable editor scope refused".into());
    }
    let market = if let Some(m) = market_panel {
        let raw: Value = serde_json::from_str(
            socket
                .read()
                .map_err(|_| "Market inventory missing")?
                .to_text()
                .map_err(|_| "Invalid Market inventory")?,
        )
        .map_err(|_| "Malformed Market inventory")?;
        let data = raw["data"].clone();
        let hash = digest(&data);
        if raw != json!({"kind":"market_inventory","scope":scope,"data":data})
            || scope["market"]["inventoryDigest"] != hash
            || data["sources"]["sources"]
                .as_array()
                .is_none_or(|a| a.len() > 40)
            || data["watchlists"]["watchlists"]
                .as_array()
                .is_none_or(|a| a.len() > 40)
            || serde_json::to_vec(&data)
                .map_err(|_| "Invalid Market inventory")?
                .len()
                > 128 * 1024
        {
            return Err("Exact bounded original Market inventory refused".into());
        }
        Some(MarketReady {
            panel: m.id.clone(),
            state: m.opaque_state["state"].clone(),
            data,
            inventory_digest: hash,
        })
    } else {
        None
    };
    let binding = PanelBinding {
        workspace_id: loaded.info.workspace_id,
        panel_id,
        host_boot: owner._bridge.stamp.boot_id.clone(),
        presentation: owner.generation.clone(),
        module_generation: scope["module"].as_str().unwrap().into(),
        owner_generation: scope["writer"].as_str().unwrap().into(),
    };
    events
        .try_send(Event::Ready(Box::new(Ready {
            binding: binding.clone(),
            panel: state,
            revision: revision.clone(),
            chart: chart.clone(),
            slots: slots.clone(),
            market: market.clone(),
        })))
        .map_err(|_| "Presentation dismissed")?;
    socket
        .get_mut()
        .set_read_timeout(Some(Duration::from_millis(150)))
        .map_err(|e| e.to_string())?;
    let mut sent: Option<(EditIntent, Action, String)> = None;
    let mut acknowledged = false;
    let mut save_sent: Option<Box<PreparedPanel>> = None;
    let mut market_sent: Option<Value> = None;
    let mut heartbeat = Instant::now();
    while live() {
        // While a confirmed bounded fixture transaction owns the Host lock,
        // do not issue a competing old-revision heartbeat. The existing owner
        // lease still expires fail-closed if terminal receipt never arrives.
        if save_sent.is_none() && heartbeat.elapsed() > Duration::from_secs(1) {
            owner.check()?;
            heartbeat = Instant::now();
        }
        if let Ok(command) = requests.try_recv() {
            match command {
                Command::Edit(req) => {
                    let Action::UpdateDrawingAnchors {
                        base_revision,
                        id,
                        points,
                    } = &req.action
                    else {
                        return Err("Only reviewed anchors supported".into());
                    };
                    if sent.is_some()
                        || req.intent.chart_id() != chart
                        || req.intent.epoch() != 1
                        || req.intent.sequence() != 1
                        || req.intent.action() != req.action
                        || *base_revision != base
                        || id != &drawing
                    {
                        return Err("Unmatched/replayed native editor command".into());
                    }
                    owner.check()?;
                    let operation = uuid::Uuid::new_v4().simple().to_string();
                    let body = json!({"kind":"edit","scope":scope,"operation":operation,"sequence":1,"confirmed":true,
                "commit":{"chartId":chart,"baseRevision":base,"syncChartIds":[],"commands":[{"type":"drawing.update","id":id,"patch":{"points":points}}]}});
                    sent = Some((req.intent, req.action, operation));
                    socket
                        .send(Message::Text(body.to_string().into()))
                        .map_err(|_| "Edit outcome unknown; no retry")?;
                }
                Command::Save(prepared, captured_market) => {
                    if !save_fixture
                        || !acknowledged
                        || save_sent.is_some()
                        || prepared.operation().binding != binding
                        || prepared.operation().expected_workspace_revision != revision
                        || prepared.state().chart_ids()
                            != slots
                                .iter()
                                .map(|s| s.chart.clone())
                                .collect::<Vec<_>>()
                                .as_slice()
                        || slots.iter().any(|slot| {
                            prepared.state().revision(&slot.chart)
                                != Some(slot.revision + u64::from(slot.epoch == 1))
                        })
                    {
                        return Err("Exact complete prepared native save capture refused".into());
                    }
                    owner.check()?;
                    let mut capture = json!({"operation":prepared.operation().id,"sequence":prepared.sequence(),"panelDigest":prepared.digest(),
                    "panelState":prepared.state().value()});
                    match (&market, captured_market) {
                        (Some(m), Some(state)) if market_state(&state) => {
                            let mut expected = m.state.clone();
                            expected["area"] = state["area"].clone();
                            if expected != state {
                                return Err("Market capture altered unrelated state".into());
                            }
                            let inventory = json!([{"panel":binding.panel_id,"kind":"module:chart","state":prepared.state().value()},
                                {"panel":m.panel,"kind":"module:market","state":state}]);
                            capture["marketState"] = state;
                            capture["marketInventoryDigest"] = json!(m.inventory_digest);
                            capture["inventoryDigest"] = json!(digest(&inventory));
                            market_sent = Some(capture.clone());
                        }
                        (None, None) => {}
                        _ => return Err("Incomplete mixed participant capture".into()),
                    }
                    let body =
                        json!({"kind":"save","scope":scope,"capture":capture,"confirmed":true});
                    save_sent = Some(prepared);
                    socket
                        .send(Message::Text(body.to_string().into()))
                        .map_err(|_| "Workspace save outcome unknown; no retry")?;
                }
            }
        }
        match socket.read() {
            Ok(Message::Binary(bytes)) => {
                let (slot, payload) = if multi {
                    decode_slot(&bytes, scope["module"].as_str().unwrap(), &slots)?
                } else {
                    (&slots[0], bytes.as_ref())
                };
                match wire::parse(payload).map_err(|e| e.to_string())? {
                    wire::Message::Frame(frame) => {
                        if let Frame::Document {
                            document, revision, ..
                        } = &frame
                        {
                            if document.id != slot.chart
                                || (*revision != slot.revision
                                    && !(slot.chart == chart
                                        && sent.is_some()
                                        && *revision == base + 1))
                            {
                                return Err("Foreign or stale scoped editor document".into());
                            }
                        }
                        let event = if multi {
                            Event::SlotFrame(slot.clone(), Box::new(frame))
                        } else {
                            Event::Frame(Box::new(frame))
                        };
                        events.try_send(event).map_err(
                            |_| "Editor bounded event queue full or presentation dismissed",
                        )?;
                    }
                    _ => return Err("Unexpected editor frame".into()),
                }
            }
            Ok(Message::Text(text)) => {
                let value: Value =
                    serde_json::from_str(&text).map_err(|_| "Malformed edit acknowledgement")?;
                if value["kind"] == "save_result" {
                    let Some(prepared) = &save_sent else {
                        return Err("Unexpected workspace save receipt".into());
                    };
                    let new_revision =
                        WorkspaceRevision::parse(value["workspaceRevision"].as_str())
                            .map_err(str::to_owned)?;
                    let receipt_hash = value["saveReceiptHash"]
                        .as_str()
                        .ok_or("Missing durable save receipt hash")?;
                    let decision = value["decision"].as_str().unwrap_or("");
                    let mut expected = json!({"kind":"save_result","scope":scope,"operation":prepared.operation().id,
                            "captureSequence":prepared.sequence(),"panelDigest":prepared.digest(),"state":prepared.state().value(),
                            "decision":decision,"workspaceRevision":new_revision.as_str(),"saveReceiptHash":receipt_hash});
                    if let Some(capture) = &market_sent {
                        for key in ["marketState", "marketInventoryDigest", "inventoryDigest"] {
                            expected[key] = capture[key].clone();
                        }
                    }
                    if receipt_hash.len() != 64
                        || !receipt_hash.bytes().all(|b| b.is_ascii_hexdigit())
                        || value != expected
                        || !(decision == "committed"
                            && new_revision.as_str().is_some()
                            && new_revision != revision
                            || decision == "aborted" && new_revision == revision)
                    {
                        return Err("Unmatched durable workspace save receipt; no retry".into());
                    }
                    let receipt = if decision == "committed" {
                        Some(Box::new(VerifiedCommitReceipt {
                            operation: prepared.operation().clone(),
                            capture_sequence: prepared.sequence(),
                            panel_digest: prepared.digest().into(),
                            persisted_panel_state: prepared.state().value().clone(),
                            workspace_revision: new_revision,
                        }))
                    } else {
                        None
                    };
                    events
                        .try_send(Event::SaveResult(
                            prepared.clone(),
                            receipt,
                            receipt_hash.into(),
                        ))
                        .map_err(|_| "Workspace save result unavailable; no retry")?;
                    // Both terminal outcomes close this one-shot save scope;
                    // never heartbeat or mount against a stale saved hash.
                    let _ = socket.close(None);
                    return Ok(());
                }
                let Some((intent, action, operation)) = &sent else {
                    return Err("Unexpected editor acknowledgement".into());
                };
                if acknowledged
                    || value
                        != json!({"kind":"ack","scope":scope,"operation":operation,"sequence":1,"status":200,"result":value["result"]})
                    || !value["result"].is_object()
                {
                    return Err("Unmatched editor acknowledgement; no retry".into());
                }
                acknowledged = true;
                events
                    .try_send(Event::Ack(
                        intent.clone(),
                        action.clone(),
                        value["result"].clone(),
                    ))
                    .map_err(|_| "Presentation dismissed")?;
            }
            Ok(Message::Close(_)) => return Err("Editor lease retired".into()),
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            Ok(_) => return Err("Unexpected editor transport message".into()),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => {
                return Err(
                    "Editor lease lost; any dispatched outcome unknown, do not resend".into(),
                );
            }
        }
    }
    let _ = socket.close(None);
    Ok(())
}

/// Independent scope wrapper, not a Chart data parser. Validate header before
/// passing the unchanged original worker payload to the shared Chart parser.
fn decode_slot<'a, 'b>(
    bytes: &'a [u8],
    module: &str,
    slots: &'b [SlotScope],
) -> Result<(&'b SlotScope, &'a [u8]), String> {
    if bytes.len() <= 45 || &bytes[..4] != b"TEX1" || &bytes[4..36] != module.as_bytes() {
        return Err("Wrong editor frame generation".into());
    }
    let slot = slots
        .get(bytes[36] as usize)
        .ok_or("Wrong editor frame slot")?;
    if u64::from_be_bytes(bytes[37..45].try_into().unwrap()) != slot.epoch {
        return Err("Wrong editor frame epoch".into());
    }
    Ok((slot, &bytes[45..]))
}
