//! Native client for Host's /ws/bridge binary envelope + JSON framing.
//! Reads use the existing real Host. Explicit user-initiated operations may open a saved
//! record, create a scratch workspace, save only a new native layout, and revision-guard rename.
//! It never registers itself as the platform window, starts modules, or overwrites a saved layout.
#[cfg(feature = "fixture-native-plugins")]
pub mod product;
use crate::model::{
    Catalog, LoadedWorkspace, Module, NativeWorkspace, OpenRecord, SavedInfo, SavedList,
    validate_name,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::{IpAddr, SocketAddr, TcpStream},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, client::IntoClientRequest};
use url::{Host, Url};

#[derive(Clone, Debug)]
pub struct Endpoint {
    url: Url,
    origin: String,
    socket: SocketAddr,
}

fn local_ip(url: &Url) -> Result<IpAddr, String> {
    match url.host() {
        Some(Host::Ipv4(ip)) if ip.is_loopback() => Ok(ip.into()),
        Some(Host::Ipv6(ip)) if ip.is_loopback() => Ok(ip.into()),
        Some(Host::Domain("localhost")) => Ok(std::net::Ipv4Addr::LOCALHOST.into()),
        _ => Err("Only local TALYX Host addresses are accepted".into()),
    }
}

impl Endpoint {
    pub fn new(url: &str, origin: &str) -> Result<Self, String> {
        let url = Url::parse(url).map_err(|e| e.to_string())?;
        let origin_url = Url::parse(origin).map_err(|e| e.to_string())?;
        let socket = SocketAddr::new(
            local_ip(&url)?,
            url.port_or_known_default().ok_or("Missing port")?,
        );
        local_ip(&origin_url)?;
        if url.scheme() != "ws"
            || url.path() != "/ws/bridge"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || origin_url.scheme() != "http"
            || origin_url.path() != "/"
            || origin_url.query().is_some()
            || origin_url.fragment().is_some()
            || !origin_url.username().is_empty()
            || origin_url.password().is_some()
        {
            return Err("Use ws://127.0.0.1:<port>/ws/bridge and a local http Origin".into());
        }
        Ok(Self {
            url,
            origin: origin_url.origin().ascii_serialization(),
            socket,
        })
    }

    pub(crate) fn chart_origin(&self) -> String {
        self.url.origin().ascii_serialization() + "/"
    }

    /// Diagnostic only. Never creates a window, edits a chart or returns a write
    /// token. A successful result may become stale immediately after receipt.
    pub fn check_native_save(
        &self,
        bridge: &mut Bridge,
        info: &SavedInfo,
    ) -> Result<NativeSaveCheck, String> {
        let before = bridge.verify_scope(info)?;
        if before.has_window || before.unsaved == Some(true) {
            return Err("Workspace is not idle at its saved snapshot".into());
        }
        let module = bridge.module_record("chart")?.module;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into();
        let url = format!("http://{}/api/platform/native-save-check", self.socket);
        // The bridge remains connected throughout the local request. Do not
        // forward its session header to redirects or configured network proxies.
        let mut response = agent
            .post(url)
            .header("x-talyx-session", &bridge.stamp.session_id)
            .send_json(json!({
                "workspaceId":info.workspace_id,
                "snapshotId":info.snapshot_id,
                "revision":info.revision,
                "bootId":bridge.stamp.boot_id,
                "pid":module.pid,
                "digest":module.digest,
            }))
            .map_err(|e| format!("Native save diagnostic unavailable: {e}"))?;
        if response.status().as_u16() != 200 {
            return Err("Native save diagnostic returned an unexpected status".into());
        }
        let result: NativeSaveCheck = response.body_mut().read_json().map_err(|e| e.to_string())?;
        result.validate(info)?;
        let after = bridge.verify_scope(info)?;
        let confirmed = bridge.module_record("chart")?.module;
        if after.has_window
            || after.unsaved == Some(true)
            || confirmed.pid != module.pid
            || confirmed.digest != module.digest
        {
            return Err("Workspace or module changed during preparation".into());
        }
        Ok(result)
    }

    /// Claim the native presented-window generation, not an Electron panel or
    /// editor. The actual UI lifecycle holds this session; only scope checks exist.
    pub fn native_window_owner(&self, info: &SavedInfo) -> Result<NativeOwnerSession, String> {
        let mut bridge = self.connect()?;
        let before = bridge.verify_scope(info)?;
        if before.has_window || before.unsaved == Some(true) {
            return Err("Ordinary workspace window is active".into());
        }
        let module = bridge.module_record("chart")?.module;
        let tcp = TcpStream::connect_timeout(&self.socket, Duration::from_secs(4))
            .map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        tcp.set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let mut url = self.url.clone();
        url.set_path("/ws/native-window-owner");
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|e| e.to_string())?;
        request.headers_mut().insert(
            "x-talyx-session",
            bridge
                .stamp
                .session_id
                .parse()
                .map_err(|_| "Invalid session header")?,
        );
        let (mut ws, _) = tungstenite::client(request, tcp).map_err(|e| e.to_string())?;
        ws.send(Message::Text(
            json!({
                "workspaceId":info.workspace_id,"snapshotId":info.snapshot_id,
                "revision":info.revision,"bootId":bridge.stamp.boot_id,
                "pid":module.pid,"digest":module.digest,
            })
            .to_string()
            .into(),
        ))
        .map_err(|e| e.to_string())?;
        let receipt = ws.read().map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_str(receipt.to_text().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let generation = value["generation"]
            .as_str()
            .ok_or("Native owner generation missing")?
            .to_owned();
        if generation.len() != 32
            || !generation.bytes().all(|b| b.is_ascii_hexdigit())
            || value != json!({"generation":generation,"writeAuthorized":false})
        {
            return Err("Invalid native window-owner receipt".into());
        }
        Ok(NativeOwnerSession {
            ws,
            _bridge: bridge,
            generation,
            sequence: 0,
        })
    }

    /// Claim a separate actual Chart module stream from a live native
    /// presentation. The module borrows its presentation for lifetime; no
    /// generic capabilities, write commits, or save methods are exposed.
    pub fn claim_chart_module<'a>(
        &self,
        owner: &'a mut NativeOwnerSession,
        info: &SavedInfo,
        chart_id: &str,
        revision: u64,
    ) -> Result<NativeChartModule<'a>, String> {
        owner.check()?;
        owner._bridge.verify_scope(info)?;
        let module = owner._bridge.module_record("chart")?.module;
        let tcp = TcpStream::connect_timeout(&self.socket, Duration::from_secs(4))
            .map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(Duration::from_secs(14)))
            .map_err(|e| e.to_string())?;
        tcp.set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let mut url = self.url.clone();
        url.set_path("/ws/native-chart-module");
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
                .map_err(|_| "Invalid session")?,
        );
        let (mut ws, _) = tungstenite::client(request, tcp).map_err(|e| e.to_string())?;
        ws.send(Message::Text(json!({
            "workspaceId":info.workspace_id,"snapshotId":info.snapshot_id,"revision":info.revision,
            "bootId":owner._bridge.stamp.boot_id,"pid":module.pid,"digest":module.digest,
            "ownerGeneration":owner.generation,"chartId":chart_id,"chartRevision":revision,
        }).to_string().into())).map_err(|e|e.to_string())?;
        let receipt = ws.read().map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_str(receipt.to_text().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let generation = value["generation"]
            .as_str()
            .ok_or("Module generation missing")?
            .to_owned();
        if generation.len() != 32
            || !generation.bytes().all(|b| b.is_ascii_hexdigit())
            || value
                != json!({"generation":generation,"ownerGeneration":owner.generation,
                "chartId":chart_id,"chartRevision":revision,"streamReady":true,"writeAuthorized":false})
        {
            return Err("Module stream receipt refused".into());
        }
        ws.get_mut()
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        Ok(NativeChartModule {
            ws,
            owner,
            endpoint: self.clone(),
            scope: info.clone(),
            pid: module.pid.ok_or("Ready module PID missing")?,
            digest: module.digest,
            generation,
            chart_id: chart_id.to_owned(),
            revision,
            sequence: 0,
            prepared: None,
            failed: false,
        })
    }

    /// Acquire a real Host+Chart candidate reservation. This is deliberately
    /// not an editing session: no write token/commit method is returned.
    pub fn reserve_native_writer<'a>(
        &self,
        bridge: &'a mut Bridge,
        info: &SavedInfo,
    ) -> Result<NativeWriterCandidate<'a>, String> {
        self.check_native_save(bridge, info)?;
        let module = bridge.module_record("chart")?.module;
        let tcp = TcpStream::connect_timeout(&self.socket, Duration::from_secs(4))
            .map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        tcp.set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let mut url = self.url.clone();
        url.set_path("/ws/native-writer-reservation");
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|e| e.to_string())?;
        request.headers_mut().insert(
            "x-talyx-session",
            bridge
                .stamp
                .session_id
                .parse()
                .map_err(|_| "Invalid session header")?,
        );
        let (mut ws, _) = tungstenite::client(request, tcp).map_err(|e| e.to_string())?;
        ws.send(Message::Text(
            json!({
                "workspaceId":info.workspace_id,"snapshotId":info.snapshot_id,
                "revision":info.revision,"bootId":bridge.stamp.boot_id,
                "pid":module.pid,"digest":module.digest,
            })
            .to_string()
            .into(),
        ))
        .map_err(|e| e.to_string())?;
        let receipt = ws.read().map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_str(receipt.to_text().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if value != json!({"reserved":true,"writeAuthorized":false}) {
            return Err("Host refused native candidate reservation".into());
        }
        Ok(NativeWriterCandidate {
            ws,
            _bridge: bridge,
        })
    }

    pub fn connect(&self) -> Result<Bridge, String> {
        let tcp = TcpStream::connect_timeout(&self.socket, Duration::from_secs(4))
            .map_err(|e| format!("Host unavailable: {e}"))?;
        tcp.set_read_timeout(Some(Duration::from_secs(8)))
            .map_err(|e| e.to_string())?;
        tcp.set_write_timeout(Some(Duration::from_secs(8)))
            .map_err(|e| e.to_string())?;
        let mut request = self
            .url
            .as_str()
            .into_client_request()
            .map_err(|e| e.to_string())?;
        request.headers_mut().insert(
            "Origin",
            self.origin.parse().map_err(|_| "Invalid Origin header")?,
        );
        let (ws, _) = tungstenite::client(request, tcp)
            .map_err(|e| format!("Bridge handshake failed (check Host Origin): {e}"))?;
        let mut bridge = Bridge {
            ws,
            serial: 0,
            stamp: HostStamp::default(),
        };
        let (welcome, _) = bridge.receive()?;
        if welcome["t"] != "welcome" || !welcome["session"].is_string() {
            return Err("Host did not send a window welcome".into());
        }
        bridge.stamp = HostStamp {
            session_id: welcome["session"].as_str().unwrap().to_owned(),
            boot_id: welcome["bootId"]
                .as_str()
                .or_else(|| welcome["host"].as_str())
                .unwrap_or("")
                .to_owned(),
        };
        Ok(bridge)
    }
}

/// A real native presentation connection. It never provides generic call,
/// mutation or commit functions, and its bridge stays alive until disposal.
pub struct NativeOwnerSession {
    ws: WebSocket<TcpStream>,
    _bridge: Bridge,
    generation: String,
    sequence: u64,
}

/// Control frames are not authorization receipts. Tungstenite queues the
/// automatic Pong on a real Ping; flush it, then continue to the exact text
/// JSON response without changing the owner sequence. Bound the number of
/// control frames and elapsed wait; no retry or acceptance of binary payload.
fn native_receipt(ws: &mut WebSocket<TcpStream>) -> Result<Value, String> {
    let started = Instant::now();
    for _ in 0..8 {
        if started.elapsed() > Duration::from_secs(5) {
            break;
        }
        match ws.read().map_err(|e| e.to_string())? {
            Message::Text(text) => return serde_json::from_str(&text).map_err(|e| e.to_string()),
            Message::Ping(_) | Message::Pong(_) => {
                ws.flush().map_err(|e| e.to_string())?;
            }
            _ => return Err("Native scope closed or returned a non-text receipt".into()),
        }
    }
    Err("Native scope control frame bound exceeded".into())
}

impl NativeOwnerSession {
    pub fn generation(&self) -> &str {
        &self.generation
    }
    pub fn check(&mut self) -> Result<(), String> {
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or("Owner sequence exhausted")?;
        self.ws
            .send(Message::Text(
                json!({"op":"check","generation":self.generation,
            "sequence":sequence})
                .to_string()
                .into(),
            ))
            .map_err(|e| e.to_string())?;
        let value = native_receipt(&mut self.ws)?;
        if value
            != json!({"generation":self.generation,"sequence":sequence,"writeAuthorized":false})
        {
            return Err("Owner operation fence refused".into());
        }
        self.sequence = sequence;
        Ok(())
    }
}

#[cfg(feature = "fixture-workspace-preview")]
pub struct LayoutSaveReceipt {
    pub loaded: LoadedWorkspace,
    pub ticket: String,
}
#[cfg(feature = "fixture-workspace-preview")]
impl NativeOwnerSession {
    fn save_geometry(
        &mut self,
        endpoint: &Endpoint,
        info: &SavedInfo,
        ticket: String,
        geometry: Value,
    ) -> Result<LayoutSaveReceipt, String> {
        self.check()?;
        let before = self._bridge.load(&info.snapshot_id)?;
        if before.info != *info {
            return Err("Saved layout changed before sending".into());
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(8)))
            .build()
            .into();
        let response = agent
            .post(format!(
                "http://{}/_disposable/native-layout-save",
                endpoint.socket
            ))
            .header("x-talyx-session", &self._bridge.stamp.session_id)
            .send_json(
                json!({"ticket":ticket,"generation":self.generation,"snapshot":info.snapshot_id,
                "revision":info.revision,"geometry":geometry}),
            );
        let mut response = response.map_err(|_|"Layout save did not return a verified receipt; inspect original saved state; no retry".to_owned())?;
        let code = response.status().as_u16();
        if matches!(code, 400 | 403 | 409) {
            let failure: Value = response
                .body_mut()
                .read_json()
                .map_err(|_| "Layout refusal receipt unreadable; no retry".to_owned())?;
            let verified = self._bridge.load(&info.snapshot_id)?;
            if verified.info == *info {
                return Err(if failure["error"] == "layout_rolled_back" {
                    "Layout save rolled back; original snapshot verified unchanged".into()
                } else {
                    format!("Layout not saved (Host {code}); original snapshot verified unchanged")
                });
            }
            return Err(
                "Layout request refused but saved scope changed; reopen original state".into(),
            );
        }
        if code != 200 {
            return Err(
                "Layout save outcome unknown; inspect original saved state; no retry".into(),
            );
        }
        let receipt: Value = response
            .body_mut()
            .read_json()
            .map_err(|_| "Layout reply unreadable; no retry".to_owned())?;
        let next = receipt["ticket"]
            .as_str()
            .filter(|x| x.len() == 64 && x.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("Layout receipt missing next private authority")?
            .to_owned();
        let after = self._bridge.load(&info.snapshot_id)?;
        if receipt.as_object().is_none_or(|v| v.len() != 4)
            || receipt["workspaceId"] != info.workspace_id
            || receipt["snapshotId"] != info.snapshot_id
            || receipt["revision"] != after.info.revision
            || after.info.revision == info.revision
            || after.workspace.panels.len() != before.workspace.panels.len()
            || after
                .workspace
                .panels
                .iter()
                .zip(&before.workspace.panels)
                .any(|(a, b)| {
                    a.id != b.id
                        || a.kind != b.kind
                        || a.title != b.title
                        || a.opaque_state != b.opaque_state
                })
        {
            return Err(
                "Layout-only save receipt or original module state mismatch; no retry".into(),
            );
        }
        Ok(LayoutSaveReceipt {
            loaded: after,
            ticket: next,
        })
    }
}
impl Drop for NativeOwnerSession {
    fn drop(&mut self) {
        let _ = self.ws.close(None);
    }
}

/// UI-frame lifetime worker. Only App::ui starts/renews it, not render() or
/// screenshots. Loss of visibility, navigation or process/session closes it;
/// a stale or revoked generation is never automatically resurrected.
/// Summary only, no document, raw snapshot, write token or mutation API.
#[derive(Debug)]
pub struct ReadOnlyPreflight {
    pub chart_id: String,
    pub chart_revision: u64,
    pub read_sequence: u64,
    pub verification_sequence: u64,
}

/// A single actual, scoped, read-only module stream. This is never an
/// editor participant, nor a permission to save. UI owns its lifetime.
#[derive(Clone, Debug)]
pub(crate) struct MountedReadProof {
    pub workspace_revision: talyx_chart_native::panel_participant::WorkspaceRevision,
    pub boot: String,
    pub presentation: String,
    pub module_generation: String,
    pub worker_pid: u32,
    pub worker_digest: String,
    pub chart: ChartRevision,
    pub epoch: u64,
    pub fence_sequence: u64,
    verified_at: std::time::Instant,
}
#[derive(Clone, Debug)]
pub(crate) enum MountedReadStatus {
    Pending,
    Active(MountedReadProof),
    Ended(String),
}
type MountState = std::sync::Arc<std::sync::Mutex<MountedReadStatus>>;
pub(crate) struct MountedReadHandle {
    live: std::sync::Arc<std::sync::atomic::AtomicBool>,
    state: MountState,
}
impl MountedReadHandle {
    pub fn stop(&self) {
        self.live.store(false, std::sync::atomic::Ordering::Release);
    }
    pub fn status(&self) -> MountedReadStatus {
        let Ok(s) = self.state.lock() else {
            return MountedReadStatus::Ended("Read scope state unavailable".into());
        };
        match &*s {
            MountedReadStatus::Active(p)
                if !self.live.load(std::sync::atomic::Ordering::Acquire)
                    || p.verified_at.elapsed() > Duration::from_secs(3) =>
            {
                MountedReadStatus::Pending
            }
            other => other.clone(),
        }
    }
}
impl Drop for MountedReadHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

enum OwnerRequest {
    #[cfg(feature = "fixture-workspace-preview")]
    LayoutSave {
        ticket: String,
        geometry: Value,
    },
    Preflight,
    Inventory(Vec<ChartRevision>),
    Mount {
        chart: ChartRevision,
        expected: Vec<ChartRevision>,
        live: std::sync::Arc<std::sync::atomic::AtomicBool>,
        state: MountState,
    },
}
enum OwnerOutcome {
    #[cfg(feature = "fixture-workspace-preview")]
    LayoutSave(Result<LayoutSaveReceipt, String>),
    Preflight(Result<ReadOnlyPreflight, String>),
    Inventory(Result<Vec<ChartRevision>, String>),
}
pub struct NativeOwnerWorker {
    presented: std::sync::Arc<std::sync::Mutex<Option<std::time::Instant>>>,
    ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    request: mpsc::SyncSender<OwnerRequest>,
    result: mpsc::Receiver<OwnerOutcome>,
}

impl NativeOwnerWorker {
    pub fn start(endpoint: Endpoint, info: SavedInfo) -> Self {
        use std::{
            sync::atomic::{AtomicBool, Ordering},
            time::Instant,
        };
        let presented = std::sync::Arc::new(std::sync::Mutex::new(Some(Instant::now())));
        let heartbeat = presented.clone();
        let ready = std::sync::Arc::new(AtomicBool::new(false));
        let running = ready.clone();
        let (request, requests) = mpsc::sync_channel(1);
        let (results, result) = mpsc::channel();
        thread::spawn(move || {
            let Ok(mut owner) = endpoint.native_window_owner(&info) else {
                return;
            };
            let live = || {
                heartbeat
                    .lock()
                    .ok()
                    .and_then(|g| *g)
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(4))
            };
            let mut mount_epoch = 0u64;
            loop {
                if !live() || owner.check().is_err() {
                    break;
                }
                running.store(true, Ordering::Release);
                for _ in 0..10 {
                    if !live() {
                        running.store(false, Ordering::Release);
                        return;
                    }
                    if let Ok(request) = requests.try_recv() {
                        // Uses the SAME actual presentation, no new owner,
                        // observer, or write. Explicit UI one-shot read request.
                        let outcome = match request {
                            #[cfg(feature = "fixture-workspace-preview")]
                            OwnerRequest::LayoutSave { ticket, geometry } => {
                                OwnerOutcome::LayoutSave(
                                    owner.save_geometry(&endpoint, &info, ticket, geometry),
                                )
                            }

                            OwnerRequest::Preflight => OwnerOutcome::Preflight(
                                run_read_only_preflight(&endpoint, &info, &mut owner, &live),
                            ),
                            OwnerRequest::Inventory(expected) => {
                                OwnerOutcome::Inventory(run_read_only_inventory(
                                    &endpoint, &info, &mut owner, &live, expected,
                                ))
                            }
                            OwnerRequest::Mount {
                                chart,
                                expected,
                                live: requested,
                                state,
                            } => {
                                let result = match mount_epoch.checked_add(1) {
                                    Some(epoch) => {
                                        mount_epoch = epoch;
                                        run_mounted_read(
                                            &endpoint,
                                            &info,
                                            &mut owner,
                                            &|| live() && requested.load(Ordering::Acquire),
                                            expected,
                                            chart,
                                            epoch,
                                            &state,
                                        )
                                    }
                                    None => Err("Read scope epoch exhausted".into()),
                                };
                                // Drop the actual module socket before publishing its terminal state.
                                if let Ok(mut status) = state.lock() {
                                    *status = MountedReadStatus::Ended(
                                        result
                                            .err()
                                            .unwrap_or_else(|| "Read scope released".into()),
                                    );
                                }
                                if !live() {
                                    running.store(false, Ordering::Release);
                                    return;
                                }
                                continue;
                            }
                        };
                        if !live() {
                            running.store(false, Ordering::Release);
                            return;
                        }
                        let _ = results.send(outcome);
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
            running.store(false, Ordering::Release);
        });
        Self {
            presented,
            ready,
            request,
            result,
        }
    }
    pub fn presented(&self) {
        if let Ok(mut last) = self.presented.lock() {
            *last = Some(std::time::Instant::now());
        }
    }
    pub fn is_ready(&self) -> bool {
        self.ready.load(std::sync::atomic::Ordering::Acquire)
    }
    /// Explicit UI confirmed diagnostic; no automatic retries.
    pub fn request_preflight(&self) -> Result<(), String> {
        if !self.is_ready() {
            return Err("Native presentation is not verified".into());
        }
        self.request
            .try_send(OwnerRequest::Preflight)
            .map_err(|_| "Read-only diagnostic request unavailable".into())
    }
    #[cfg(feature = "fixture-workspace-preview")]
    pub fn request_layout_save(&self, ticket: String, geometry: Value) -> Result<(), String> {
        if !self.is_ready() {
            return Err("Actual native presentation not verified".into());
        }
        self.request
            .try_send(OwnerRequest::LayoutSave { ticket, geometry })
            .map_err(|_| "Layout save request unavailable".into())
    }
    #[cfg(feature = "fixture-workspace-preview")]
    pub fn take_layout_save(&self) -> Option<Result<LayoutSaveReceipt, String>> {
        match self.result.try_recv().ok()? {
            OwnerOutcome::LayoutSave(result) => Some(result),
            _ => Some(Err("Unexpected layout save receipt".into())),
        }
    }
    pub fn take_preflight(&self) -> Option<Result<ReadOnlyPreflight, String>> {
        match self.result.try_recv().ok()? {
            OwnerOutcome::Preflight(result) => Some(result),
            OwnerOutcome::Inventory(_) => Some(Err("Mismatched native diagnostic result".into())),
            #[cfg(feature = "fixture-workspace-preview")]
            OwnerOutcome::LayoutSave(_) => Some(Err("Mismatched native diagnostic result".into())),
        }
    }
    pub(crate) fn request_inventory(&self, expected: Vec<ChartRevision>) -> Result<(), String> {
        if !self.is_ready() {
            return Err("Native presentation not verified".into());
        }
        self.request
            .try_send(OwnerRequest::Inventory(expected))
            .map_err(|_| "Inventory request unavailable".into())
    }
    pub(crate) fn mount_read_scope(
        &self,
        expected: Vec<ChartRevision>,
        chart: ChartRevision,
    ) -> Result<MountedReadHandle, String> {
        if !self.is_ready() || !expected.contains(&chart) {
            return Err("Exact verified inventory and live presentation required".into());
        }
        let live = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let state = std::sync::Arc::new(std::sync::Mutex::new(MountedReadStatus::Pending));
        self.request
            .try_send(OwnerRequest::Mount {
                chart,
                expected,
                live: live.clone(),
                state: state.clone(),
            })
            .map_err(|_| "Read scope request unavailable".to_owned())?;
        Ok(MountedReadHandle { live, state })
    }
    pub(crate) fn take_inventory(&self) -> Option<Result<Vec<ChartRevision>, String>> {
        match self.result.try_recv().ok()? {
            OwnerOutcome::Inventory(result) => Some(result),
            OwnerOutcome::Preflight(_) => Some(Err("Mismatched native diagnostic result".into())),
            #[cfg(feature = "fixture-workspace-preview")]
            OwnerOutcome::LayoutSave(_) => Some(Err("Mismatched native diagnostic result".into())),
        }
    }
}

fn run_read_only_inventory(
    endpoint: &Endpoint,
    info: &SavedInfo,
    owner: &mut NativeOwnerSession,
    live: &impl Fn() -> bool,
    expected: Vec<ChartRevision>,
) -> Result<Vec<ChartRevision>, String> {
    if !live() {
        return Err("Native presentation dismissed".into());
    }
    owner.check()?;
    // Actual Host derives and verifies all saved Chart revisions/rows, never
    // trusting caller's local manifest. This is not mounted editor readiness.
    let complete = endpoint.check_native_save(&mut owner._bridge, info)?;
    if complete.write_authorized || complete.charts != expected || !live() {
        return Err("Complete saved participant inventory changed".into());
    }
    owner.check()?;
    if !live() {
        return Err("Native presentation dismissed".into());
    }
    Ok(complete.charts)
}

/// Existing official route only. One explicitly confirmed document read; the
/// subsequent heartbeat prepares then cancels the SAME read intent and never
/// commits again. Revalidate exact Host + worker scope on both operations.
fn run_mounted_read(
    endpoint: &Endpoint,
    info: &SavedInfo,
    owner: &mut NativeOwnerSession,
    live: &impl Fn() -> bool,
    expected: Vec<ChartRevision>,
    chart: ChartRevision,
    epoch: u64,
    state: &MountState,
) -> Result<(), String> {
    use talyx_chart_native::panel_participant::WorkspaceRevision;
    if !live() {
        return Err("Read scope dismissed".into());
    }
    let revision = WorkspaceRevision::parse(Some(&info.revision)).map_err(str::to_owned)?;
    let verified = run_read_only_inventory(endpoint, info, owner, live, expected)?;
    if !verified.contains(&chart) {
        return Err("Chart not in verified inventory".into());
    }
    let mut module = endpoint.claim_chart_module(owner, info, &chart.chart_id, chart.revision)?;
    if !live() {
        return Err("Read scope dismissed".into());
    }
    module.prepare(NativeChartIntent::ReadDocument)?;
    if !live() {
        let _ = module.cancel();
        return Err("Read scope dismissed".into());
    }
    // Exact scope and document identity checked by the existing receipt verifier.
    let _document = module.commit_read(true)?;
    drop(_document);
    let binding = module.save_binding();
    let mut proof = MountedReadProof {
        workspace_revision: revision,
        boot: binding.stamp.boot_id,
        presentation: binding.presentation,
        module_generation: binding.module,
        worker_pid: binding.pid,
        worker_digest: binding.digest,
        chart,
        epoch,
        fence_sequence: module.save_position().0,
        verified_at: std::time::Instant::now(),
    };
    let started = std::time::Instant::now();
    while live() {
        // Explicit diagnostics are bounded. The original operation fence
        // remembers seen IDs, so do not keep an indefinite idle claim.
        if started.elapsed() >= Duration::from_secs(120) {
            return Err("Read scope inspection expired; select again explicitly".into());
        }
        proof.fence_sequence = module.save_position().0;
        proof.verified_at = std::time::Instant::now();
        *state.lock().map_err(|_| "Read scope status unavailable")? =
            MountedReadStatus::Active(proof.clone());
        for _ in 0..8 {
            if !live() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(100));
        }
        if !live() {
            return Ok(());
        }
        module.prepare(NativeChartIntent::ReadDocument)?;
        module.cancel()?;
    }
    Ok(())
}

fn run_read_only_preflight(
    endpoint: &Endpoint,
    info: &SavedInfo,
    owner: &mut NativeOwnerSession,
    live: &impl Fn() -> bool,
) -> Result<ReadOnlyPreflight, String> {
    let check_live = || {
        if live() {
            Ok(())
        } else {
            Err("Native presentation dismissed".to_owned())
        }
    };
    check_live()?;
    owner.check()?;
    // The real Host rejects ordinary owner or active Chart observer. It
    // derives the complete saved inventory; there is no caller-supplied chart.
    let complete = endpoint.check_native_save(&mut owner._bridge, info)?;
    let [chart] = complete.charts.as_slice() else {
        return Err("Read-only lifecycle currently requires one complete saved Chart".into());
    };
    check_live()?;
    let mut module = endpoint.claim_chart_module(owner, info, &chart.chart_id, chart.revision)?;
    let mut lifecycle = crate::save_lifecycle::NativeSaveLifecycle::new(&mut module)?;
    let ticket = lifecycle.prepare_save()?;
    if let Err(error) = check_live() {
        let _ = lifecycle.cancel(&ticket);
        return Err(error);
    }
    let capture = lifecycle.capture_state(&ticket, true)?;
    check_live()?;
    let receipt = lifecycle.acknowledge_read_only(&capture)?;
    check_live()?;
    if receipt.write_authorized()
        || !receipt.different_verification_operation()
        || receipt.capture().chart_revision() != chart.revision
    {
        return Err("Read-only receipt mismatch".into());
    }
    Ok(ReadOnlyPreflight {
        chart_id: chart.chart_id.clone(),
        chart_revision: chart.revision,
        read_sequence: receipt.read_sequence(),
        verification_sequence: receipt.verification_sequence(),
    })
}

impl Drop for NativeOwnerWorker {
    fn drop(&mut self) {
        self.ready
            .store(false, std::sync::atomic::Ordering::Release);
        if let Ok(mut last) = self.presented.lock() {
            *last = None;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeChartIntent {
    ReadDocument,
    WritePreflight,
}
impl NativeChartIntent {
    fn wire(self) -> &'static str {
        match self {
            Self::ReadDocument => "read_chart",
            Self::WritePreflight => "write_chart",
        }
    }
}

/// Actual Chart stream owner, distinct from the native presentation and
/// writer candidate. Only a confirmed read can execute; write intent is
/// cancellable preflight. A failed operation retires the local generation.
pub struct NativeChartModule<'a> {
    ws: WebSocket<TcpStream>,
    owner: &'a mut NativeOwnerSession,
    endpoint: Endpoint,
    scope: SavedInfo,
    pid: u32,
    digest: String,
    generation: String,
    chart_id: String,
    revision: u64,
    sequence: u64,
    prepared: Option<(String, NativeChartIntent)>,
    failed: bool,
}
impl NativeChartModule<'_> {
    pub fn generation(&self) -> &str {
        &self.generation
    }

    pub(crate) fn save_binding(&self) -> crate::save_lifecycle::Binding {
        crate::save_lifecycle::Binding {
            scope: self.scope.clone(),
            stamp: self.owner._bridge.stamp.clone(),
            presentation: self.owner.generation.clone(),
            module: self.generation.clone(),
            pid: self.pid,
            digest: self.digest.clone(),
            chart_id: self.chart_id.clone(),
            chart_revision: self.revision,
        }
    }

    pub(crate) fn save_position(&self) -> (u64, Option<&str>) {
        (
            self.sequence,
            self.prepared.as_ref().map(|(id, _)| id.as_str()),
        )
    }

    /// Exact Host snapshot JSON (including unknown state) for read-only
    /// capture. Never serialize LoadedWorkspace, which drops opaque state.
    pub(crate) fn capture_saved_snapshot(&mut self) -> Result<Value, String> {
        if self.failed {
            return Err("Module generation retired".into());
        }
        self.failed = true;
        self.owner.check()?;
        let bridge = &mut self.owner._bridge;
        let before = bridge.verify_scope(&self.scope)?;
        let module = bridge.module_record("chart")?.module;
        if before.has_window
            || before.unsaved == Some(true)
            || module.pid != Some(self.pid)
            || module.digest != self.digest
        {
            return Err("Saved scope or module identity changed".into());
        }
        let raw: Value = bridge.query(Query::Load(self.scope.snapshot_id.clone()))?;
        let loaded: LoadedWorkspace =
            serde_json::from_value(raw.clone()).map_err(|e| e.to_string())?;
        loaded.validate()?;
        if loaded.info != self.scope {
            return Err("Saved snapshot scope changed".into());
        }
        // The real Host diagnostic checks the complete persisted inventory
        // and live saved cache through /charts/native-save-check. Merely
        // reading the selected module document could omit hidden unsaved rows.
        let complete = self.endpoint.check_native_save(bridge, &self.scope)?;
        if complete.charts.len() != 1
            || complete.charts[0].chart_id != self.chart_id
            || complete.charts[0].revision != self.revision
            || complete.write_authorized
        {
            return Err("Complete actual Chart inventory changed".into());
        }
        let after = bridge.verify_scope(&self.scope)?;
        let module = bridge.module_record("chart")?.module;
        if after.has_window
            || after.unsaved == Some(true)
            || module.pid != Some(self.pid)
            || module.digest != self.digest
        {
            return Err("Saved scope changed during capture".into());
        }
        self.owner.check()?;
        self.failed = false;
        Ok(raw)
    }

    pub(crate) fn retire(&mut self) {
        self.failed = true;
        let _ = self.ws.close(None);
    }

    fn operation(
        &mut self,
        phase: &str,
        id: &str,
        action: NativeChartIntent,
        confirmation: Option<bool>,
    ) -> Result<Option<Value>, String> {
        if self.failed {
            return Err("Module generation retired".into());
        }
        self.failed = true; // only a fully validated receipt may clear this
        self.owner.check()?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or("Module sequence exhausted")?;
        let mut body = json!({"generation":self.generation,"sequence":sequence,"op":phase,
            "operationId":id,"action":action.wire(),"chartRevision":self.revision});
        if let Some(confirmed) = confirmation {
            body["confirmed"] = json!(confirmed);
        }
        self.ws
            .send(Message::Text(body.to_string().into()))
            .map_err(|e| e.to_string())?;
        let value = native_receipt(&mut self.ws)?;
        let data = verify_module_receipt(body, value, &self.chart_id, self.revision)?;
        self.sequence = sequence;
        self.failed = false;
        Ok(data)
    }
    pub fn prepare(&mut self, intent: NativeChartIntent) -> Result<(), String> {
        if self.prepared.is_some() {
            return Err("Intent already prepared".into());
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.operation("prepare", &id, intent, None)?;
        self.prepared = Some((id, intent));
        Ok(())
    }
    pub fn cancel(&mut self) -> Result<(), String> {
        let (id, intent) = self.prepared.clone().ok_or("No prepared intent")?;
        self.operation("cancel", &id, intent, None)?;
        self.prepared = None;
        Ok(())
    }
    pub fn commit_read(&mut self, confirmed: bool) -> Result<Value, String> {
        let (id, intent) = self.prepared.clone().ok_or("No prepared intent")?;
        if !confirmed || intent != NativeChartIntent::ReadDocument {
            return Err("Only explicitly confirmed read may execute".into());
        }
        let data = self
            .operation("commit", &id, intent, Some(true))?
            .ok_or("Missing read receipt")?;
        self.prepared = None;
        Ok(data)
    }
}
/// Shared by the actual wire path and focused malformed-ack tests.
fn verify_module_receipt(
    mut expected: Value,
    mut value: Value,
    chart: &str,
    revision: u64,
) -> Result<Option<Value>, String> {
    let data = value
        .as_object_mut()
        .ok_or("Malformed module receipt")?
        .remove("data");
    let commit = expected["op"] == "commit";
    expected["writeAuthorized"] = json!(false);
    if value != expected || commit != data.is_some() {
        return Err("Module operation fence refused".into());
    }
    if let Some(ref data) = data {
        if data["chartId"] != chart
            || data["revision"] != revision
            || !data["document"].is_object()
            || data["document"]["id"] != chart
        {
            return Err("Module read changed chart scope".into());
        }
    }
    Ok(data)
}

impl Drop for NativeChartModule<'_> {
    fn drop(&mut self) {
        let _ = self.ws.close(None);
    }
}

/// The only operation is lifetime release. The bridge is borrowed so this
/// candidate cannot outlive it or masquerade as an independently shown window.
pub struct NativeWriterCandidate<'a> {
    ws: WebSocket<TcpStream>,
    _bridge: &'a mut Bridge,
}

impl Drop for NativeWriterCandidate<'_> {
    fn drop(&mut self) {
        let _ = self.ws.close(None);
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeSaveCheck {
    pub workspace_id: String,
    pub snapshot_id: String,
    pub revision: String,
    pub charts: Vec<ChartRevision>,
    pub write_authorized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChartRevision {
    pub chart_id: String,
    pub revision: u64,
}

impl NativeSaveCheck {
    pub fn validate(&self, info: &SavedInfo) -> Result<(), String> {
        if self.workspace_id != info.workspace_id
            || self.snapshot_id != info.snapshot_id
            || self.revision != info.revision
            || self.write_authorized
            || !(1..=8).contains(&self.charts.len())
            || self
                .charts
                .iter()
                .any(|c| c.chart_id.is_empty() || c.revision >= (1 << 53))
            || self
                .charts
                .windows(2)
                .any(|p| p[0].chart_id >= p[1].chart_id)
        {
            return Err("Host returned an invalid read-only preparation diagnostic".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostStamp {
    pub session_id: String,
    pub boot_id: String,
}

pub struct Bridge {
    stamp: HostStamp,
    ws: WebSocket<TcpStream>,
    serial: u64,
}

enum Query {
    Workspaces,
    Modules,
    ModuleStates,
    Definition(String),
    Open,
    Load(String),
    OpenSaved(String),
    #[cfg(feature = "fixture-workspace-preview")]
    FocusOriginal(String),
    OpenNew {
        workspace: String,
        name: String,
    },
    SaveNew {
        workspace: String,
        body: Value,
    },
    Rename {
        snapshot: String,
        revision: String,
        name: String,
    },
}
impl Query {
    fn capability(&self) -> (&'static str, Value) {
        match self {
            Self::Workspaces => ("platform.workspace.list", json!({})),
            Self::Modules => ("platform.modules.definitions", json!({})),
            Self::ModuleStates => ("platform.modules.list", json!({})),
            Self::Definition(module) => ("platform.modules.definitions", json!({"module":module})),
            Self::Open => ("platform.workspace.list_open", json!({})),
            Self::Load(id) => ("platform.workspace.load", json!({"snapshotId":id})),
            #[cfg(feature = "fixture-workspace-preview")]
            Self::FocusOriginal(workspace) => (
                "platform.workspace.focus",
                json!({"workspaceId":workspace,"newWindow":false}),
            ),
            Self::OpenSaved(id) => (
                "platform.workspace.open",
                json!({"snapshotId":id,"show":false}),
            ),
            Self::OpenNew { workspace, name } => (
                "platform.workspace.open",
                json!({"workspaceId":workspace,"name":name,"show":false}),
            ),
            Self::SaveNew { body, .. } => ("platform.workspace.save", body.clone()),
            Self::Rename {
                snapshot,
                revision,
                name,
            } => (
                "platform.workspace.rename",
                json!({"snapshotId":snapshot,"expectedRevision":revision,"name":name}),
            ),
        }
    }
    fn workspace(&self) -> Option<&str> {
        match self {
            Self::SaveNew { workspace, .. } => Some(workspace),
            _ => None,
        }
    }
}

impl Bridge {
    fn receive(&mut self) -> Result<(Value, Value), String> {
        loop {
            let bytes = match self
                .ws
                .read()
                .map_err(|e| format!("Bridge read failed: {e}"))?
            {
                Message::Binary(bytes) => bytes.to_vec(),
                Message::Text(text) => text.as_bytes().to_vec(),
                Message::Close(_) => return Err("Host closed the bridge".into()),
                _ => continue,
            };
            return decode(&bytes);
        }
    }

    fn query<T: serde::de::DeserializeOwned>(&mut self, query: Query) -> Result<T, String> {
        let (cap, body) = query.capability();
        self.wire_call(cap, body, query.workspace())
    }

    fn wire_call<T: serde::de::DeserializeOwned>(
        &mut self,
        cap: &str,
        body: Value,
        workspace: Option<&str>,
    ) -> Result<T, String> {
        self.serial += 1;
        let id = format!("native-{}", self.serial);
        let mut head = json!({"t":"call","cap":cap,"id":id});
        if let Some(ws) = workspace {
            head["ws"] = json!(ws);
        }
        let frame = format!("{}\n{}", head, body);
        self.ws
            .send(Message::Binary(frame.into_bytes().into()))
            .map_err(|e| format!("Bridge send failed: {e}"))?;
        // This shell is never registered as a live Host window. Refuse unexpected inbound calls.
        for _ in 0..64 {
            let (header, body) = self.receive()?;
            if header["t"] == "call" {
                let err = json!({"t":"error","id":header["id"],"err":{"code":"unsupported","message":"Native preview does not implement window actions","execution":"not_started","effects":"none"}});
                self.ws
                    .send(Message::Binary(format!("{err}\n").into_bytes().into()))
                    .map_err(|e| format!("Bridge send failed: {e}"))?;
            } else if header["id"] == id && header["t"] == "result" {
                return serde_json::from_value(body)
                    .map_err(|e| format!("Host response did not match the shell contract: {e}"));
            } else if header["id"] == id && header["t"] == "error" {
                return Err(format!(
                    "Host rejected {cap}: {}",
                    header["err"]["message"].as_str().unwrap_or("unknown error")
                ));
            }
        }
        Err("Host response limit exceeded".into())
    }

    pub fn stamp(&self) -> &HostStamp {
        &self.stamp
    }

    fn module_record(&mut self, id: &str) -> Result<Definition, String> {
        if id == "platform"
            || id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err("Invalid native module owner".into());
        }
        let mut rows: Vec<Definition> = self.query(Query::Definition(id.into()))?;
        if rows.len() != 1 || rows[0].module.id != id {
            return Err("Host did not return the exact module".into());
        }
        let record = rows.pop().unwrap();
        if record.module.source != "official"
            || !record.module.enabled
            || record.module.state != "ready"
            || record.module.pid.is_none()
            || record.module.digest.is_empty()
        {
            return Err(
                "Native adapter requires an enabled, ready official module process with identity"
                    .into(),
            );
        }
        Ok(record)
    }
    fn verify_scope(&mut self, info: &SavedInfo) -> Result<OpenRecord, String> {
        let list: SavedList = self.query(Query::Workspaces)?;
        if !list.saved.iter().any(|r| {
            r.workspace_id == info.workspace_id
                && r.snapshot_id == info.snapshot_id
                && r.revision == info.revision
        }) {
            return Err(
                "Saved workspace changed; reopen its current revision before inspecting".into(),
            );
        }
        let open: Vec<OpenRecord> = self.query(Query::Open)?;
        open.into_iter()
            .find(|r| {
                r.workspace_id == info.workspace_id
                    && r.snapshot_id.as_deref() == Some(&info.snapshot_id)
            })
            .ok_or(
                "Workspace is no longer open on Host; explicitly reopen it before inspecting"
                    .into(),
            )
    }
    pub(crate) fn read_module(
        &mut self,
        request: &ModuleRead,
    ) -> Result<ModuleObservation, String> {
        self.read_module_scoped(request, false)
    }

    /// Fixed operation, not a dynamic effect-branch bypass or generic Agent proxy.
    #[cfg(feature = "fixture-agent-preview")]
    pub(crate) fn read_agent_metadata(
        &mut self,
        scope: &SavedInfo,
    ) -> Result<ModuleObservation, String> {
        self.read_module_scoped(
            &ModuleRead {
                scope: scope.clone(),
                module: "agent".into(),
                action: "chat".into(),
                body: json!({"operation":{"op":"list_metadata","offset":0}}),
            },
            true,
        )
    }

    fn read_module_scoped(
        &mut self,
        request: &ModuleRead,
        agent_metadata: bool,
    ) -> Result<ModuleObservation, String> {
        if self.stamp.boot_id.is_empty() {
            return Err("Host boot identity unavailable".into());
        }
        let before = self.verify_scope(&request.scope)?;
        if agent_metadata && (before.has_window || before.unsaved == Some(true)) {
            return Err("Ordinary workspace owner takes priority before metadata read".into());
        }
        let record = self.module_record(&request.module)?;
        let action = record
            .contract
            .get("actions")
            .and_then(|v| v.get(&request.action))
            .ok_or("Action is not declared by the official module")?;
        let public_non_task = action["task"] == false
            && !action
                .get("callers")
                .is_some_and(|v| !v.as_array().is_some_and(|a| a.iter().any(|s| s == "user")));
        let read_only = if agent_metadata {
            #[cfg(feature = "fixture-agent-preview")]
            {
                request.module == "agent"
                    && request.action == "chat"
                    && request.body == json!({"operation":{"op":"list_metadata","offset":0}})
                    && agent_metadata_contract(action)
            }
            #[cfg(not(feature = "fixture-agent-preview"))]
            {
                false
            }
        } else {
            action["effects"] == json!(["read"])
        };
        if !public_non_task || !read_only {
            return Err(
                "Native inspection only accepts explicitly declared public non-task read actions"
                    .into(),
            );
        }
        let cap = format!("{}.{}", request.module, request.action);
        let data: Value = self.wire_call(
            &cap,
            request.body.clone(),
            Some(&request.scope.workspace_id),
        )?;
        let confirmed = self.module_record(&request.module)?;
        let after = self.verify_scope(&request.scope)?;
        if confirmed.module.pid != record.module.pid
            || confirmed.module.digest != record.module.digest
        {
            return Err(
                "Module restarted or changed during inspection; discard and refresh manually"
                    .into(),
            );
        }
        Ok(ModuleObservation {
            stamp: self.stamp.clone(),
            module: confirmed.module,
            data,
            other_window: before.has_window || after.has_window,
            unsaved: before.unsaved == Some(true) || after.unsaved == Some(true),
            reconnected: false,
            host_restarted: false,
        })
    }

    /// Exact installed-module static definition only. No log, data, action
    /// invocation, settings or module lifecycle operation is exposed.
    pub fn module_capabilities(
        &mut self,
        scope: &CapabilityScope,
    ) -> Result<ModuleCapabilities, String> {
        if scope.boot_id != self.stamp.boot_id {
            return Err("Host changed before capability inspection".into());
        }
        let rows: Vec<Definition> = self.query(Query::Definition(scope.id.clone()))?;
        let [record] = rows.as_slice() else {
            return Err("Host did not return the exact module definition".into());
        };
        if !scope.matches(&self.stamp.boot_id, &record.module) {
            return Err("Module definition changed before capability inspection".into());
        }
        project_capabilities(record)
    }

    pub fn catalog(&mut self) -> Result<Catalog, String> {
        let mut catalog = Catalog {
            boot_id: self.stamp.boot_id.clone(),
            workspaces: self.query(Query::Workspaces)?,
            modules: self.query(Query::Modules)?,
            unreadable_modules: vec![],
            open: self.query(Query::Open)?,
        };
        catalog.include_unreadable(self.query(Query::ModuleStates)?);
        catalog.normalize();
        Ok(catalog)
    }

    pub fn load(&mut self, snapshot: &str) -> Result<LoadedWorkspace, String> {
        let mut loaded: LoadedWorkspace = self.query(Query::Load(snapshot.to_owned()))?;
        loaded.boot_id = self.stamp.boot_id.clone();
        loaded.validate()?;
        if loaded.info.snapshot_id != snapshot {
            return Err("Host returned a different snapshot".into());
        }
        Ok(loaded)
    }
    /// Explicit open in Host without mounting/focusing an Electron window. An already-open
    /// record is left entirely alone (including any unsaved presentation from that other window).
    pub fn open_saved(&mut self, snapshot: &str) -> Result<LoadedWorkspace, String> {
        self.open_verified(snapshot, None)
    }

    /// User selected a catalog entry; do not silently substitute a newer
    /// revision or retarget a different already-open Host snapshot.
    pub fn open_catalog(&mut self, expected: &SavedInfo) -> Result<LoadedWorkspace, String> {
        self.open_verified(&expected.snapshot_id, Some(expected))
    }
    fn open_verified(
        &mut self,
        snapshot: &str,
        expected: Option<&SavedInfo>,
    ) -> Result<LoadedWorkspace, String> {
        let loaded = self.load(snapshot)?;
        if expected.is_some_and(|e| {
            e.workspace_id != loaded.info.workspace_id
                || e.snapshot_id != loaded.info.snapshot_id
                || e.revision != loaded.info.revision
        }) {
            return Err(
                "Saved workspace changed; refresh the catalog and select its current revision"
                    .into(),
            );
        }
        let existing: Vec<OpenRecord> = self.query(Query::Open)?;
        if let Some(record) = existing
            .iter()
            .find(|r| r.workspace_id == loaded.info.workspace_id)
        {
            if record.snapshot_id.as_deref() != Some(snapshot) {
                return Err(
                    "Host has a different open snapshot; native preview will not displace it"
                        .into(),
                );
            }
        } else {
            let opened: OpenRecord = self.query(Query::OpenSaved(snapshot.to_owned()))?;
            if opened.workspace_id != loaded.info.workspace_id
                || opened.snapshot_id.as_deref() != Some(snapshot)
            {
                return Err("Host opened an unexpected workspace".into());
            }
        }
        // Confirm after the open/read path; not an atomic Host write lock.
        let after: Vec<OpenRecord> = self.query(Query::Open)?;
        if !after.iter().any(|r| {
            r.workspace_id == loaded.info.workspace_id && r.snapshot_id.as_deref() == Some(snapshot)
        }) {
            return Err(
                "Workspace closed or changed during open; refresh before trying again".into(),
            );
        }
        let fresh = self.load(snapshot)?;
        if fresh.info.workspace_id != loaded.info.workspace_id
            || fresh.info.revision != loaded.info.revision
        {
            return Err("Saved workspace changed during open; refresh before trying again".into());
        }
        Ok(fresh)
    }

    /// Original Host's actual shell/window focus contract. Never impersonate
    /// an Electron shell, launch a new process, or infer a mount from a click.
    /// The original endpoint must return only after workspace.shown.
    #[cfg(feature = "fixture-workspace-preview")]
    pub fn focus_original(&mut self, expected: &SavedInfo) -> Result<(), String> {
        let loaded = self.load(&expected.snapshot_id)?;
        if loaded.info != *expected {
            return Err("Saved workspace changed; refresh before opening original".into());
        }
        self.verify_scope(expected)?;
        let response: Value = self.query(Query::FocusOriginal(expected.workspace_id.clone()))?;
        if response["workspaceId"] != expected.workspace_id || response["hasWindow"] != true {
            return Err("Original window focus not verified".into());
        }
        let shown = self.verify_scope(expected)?;
        if !shown.has_window {
            return Err("Original window not mounted".into());
        }
        Ok(())
    }

    pub fn rename_saved(
        &mut self,
        info: &SavedInfo,
        name: &str,
    ) -> Result<LoadedWorkspace, String> {
        let name = validate_name(name)?.to_owned();
        // Never rename by workspace name or unguarded snapshot: concurrent edits are a conflict.
        let result: Value = self.query(Query::Rename {
            snapshot: info.snapshot_id.clone(),
            revision: info.revision.clone(),
            name: name.clone(),
        })?;
        if result["workspaceId"] != info.workspace_id || result["snapshotId"] != info.snapshot_id {
            return Err("Host returned an unexpected rename receipt; refresh the catalog".into());
        }
        let verified = self.load(&info.snapshot_id)?;
        if verified.info.name != name || result["revision"] != verified.info.revision {
            return Err("Rename could not be verified; refresh before retrying".into());
        }
        Ok(verified)
    }

    /// Save only an explicitly named, new scratch arrangement. If a previous request committed
    /// and its response was lost, reconcile by this application's UUID; never overwrite it.
    pub fn save_new(
        &mut self,
        workspace: &NativeWorkspace,
        name: &str,
    ) -> Result<LoadedWorkspace, String> {
        let body = workspace.save_request(name)?;
        let clean_name = validate_name(name)?;
        let saved: SavedList = self.query(Query::Workspaces)?;
        if let Some(info) = saved.saved.iter().find(|r| r.workspace_id == workspace.id) {
            return self.verify_new(&info.snapshot_id, workspace, clean_name, &body);
        }
        if saved
            .saved
            .iter()
            .any(|r| r.name.to_lowercase() == clean_name.to_lowercase())
        {
            return Err("A saved workspace already has this name; choose a different name".into());
        }
        let open: Vec<OpenRecord> = self.query(Query::Open)?;
        if let Some(existing) = open.iter().find(|r| r.workspace_id == workspace.id) {
            if let Some(snapshot) = &existing.snapshot_id {
                return self.verify_new(snapshot, workspace, clean_name, &body);
            }
            if existing.has_window || existing.unsaved == Some(true) {
                return Err(
                    "Scratch workspace now has another active window; refusing to save over it"
                        .into(),
                );
            }
        } else {
            let opened: OpenRecord = self.query(Query::OpenNew {
                workspace: workspace.id.clone(),
                name: clean_name.to_owned(),
            })?;
            if opened.workspace_id != workspace.id
                || opened.snapshot_id.is_some()
                || opened.has_window
            {
                return Err(
                    "Host did not open the new isolated scratch workspace; refusing to save".into(),
                );
            }
        }
        let receipt: Value = self.query(Query::SaveNew {
            workspace: workspace.id.clone(),
            body: body.clone(),
        })?;
        let id = receipt["snapshotId"]
            .as_str()
            .ok_or("Save receipt missing snapshotId; refresh before retrying")?;
        if receipt["workspaceId"] != workspace.id || receipt["name"] != clean_name {
            return Err("Unexpected save receipt; refresh before retrying".into());
        }
        let verified = self.verify_new(id, workspace, clean_name, &body)?;
        if receipt["revision"] != verified.info.revision {
            return Err("Saved revision changed during verification".into());
        }
        Ok(verified)
    }

    fn verify_new(
        &mut self,
        id: &str,
        workspace: &NativeWorkspace,
        name: &str,
        body: &Value,
    ) -> Result<LoadedWorkspace, String> {
        let loaded = self.load(id)?;
        if loaded.info.workspace_id != workspace.id
            || loaded.info.name != name
            || loaded.workspace.layout != body["workspace"]["layout"]
            || loaded.workspace.active_panel_id.as_deref()
                != body["workspace"]["activePanelId"].as_str()
            || loaded
                .workspace
                .panels
                .iter()
                .map(|p| (&p.id, &p.kind))
                .ne(workspace.panels.iter().map(|p| (&p.id, &p.kind)))
            || loaded
                .workspace
                .panels
                .iter()
                .zip(body["workspace"]["panels"].as_array().into_iter().flatten())
                .any(|(p, v)| p.opaque_state != v["state"])
        {
            return Err(
                "Saved scratch no longer matches the requested layout; no overwrite attempted"
                    .into(),
            );
        }
        Ok(loaded)
    }
}

pub fn decode(bytes: &[u8]) -> Result<(Value, Value), String> {
    let split = bytes
        .iter()
        .position(|b| *b == b'\n')
        .unwrap_or(bytes.len());
    let header =
        serde_json::from_slice(&bytes[..split]).map_err(|e| format!("Invalid envelope: {e}"))?;
    let body = if split + 1 < bytes.len() {
        serde_json::from_slice(&bytes[split + 1..]).map_err(|e| format!("Invalid body: {e}"))?
    } else {
        Value::Null
    };
    Ok((header, body))
}

pub enum Reply {
    Catalog(Result<Catalog, String>),
    Loaded(Result<LoadedWorkspace, String>),
    Saved(Result<LoadedWorkspace, String>),
    Renamed(Result<LoadedWorkspace, String>),
    #[cfg(feature = "fixture-workspace-preview")]
    Focused(Result<(), String>),
    Capabilities(u64, CapabilityScope, Result<ModuleCapabilities, String>),
}

/// Network calls execute on worker threads; no socket operation on the GUI thread.
pub fn fetch_catalog(endpoint: Endpoint, sender: mpsc::Sender<Reply>) {
    thread::spawn(move || {
        let _ = sender.send(Reply::Catalog(
            endpoint.connect().and_then(|mut b| b.catalog()),
        ));
    });
}

#[cfg(feature = "fixture-workspace-preview")]
pub fn focus_original(endpoint: Endpoint, expected: SavedInfo, sender: mpsc::Sender<Reply>) {
    thread::spawn(move || {
        let _ = sender.send(Reply::Focused(
            endpoint
                .connect()
                .and_then(|mut b| b.focus_original(&expected)),
        ));
    });
}

pub fn fetch_capabilities(
    endpoint: Endpoint,
    request: u64,
    scope: CapabilityScope,
    sender: mpsc::Sender<Reply>,
) {
    thread::spawn(move || {
        let result = endpoint
            .connect()
            .and_then(|mut b| b.module_capabilities(&scope));
        let _ = sender.send(Reply::Capabilities(request, scope, result));
    });
}

pub fn fetch_workspace(endpoint: Endpoint, snapshot: String, sender: mpsc::Sender<Reply>) {
    thread::spawn(move || {
        let _ = sender.send(Reply::Loaded(
            endpoint.connect().and_then(|mut b| b.open_saved(&snapshot)),
        ));
    });
}

pub fn fetch_catalog_workspace(
    endpoint: Endpoint,
    expected: SavedInfo,
    sender: mpsc::Sender<Reply>,
) {
    thread::spawn(move || {
        let _ = sender.send(Reply::Loaded(
            endpoint
                .connect()
                .and_then(|mut b| b.open_catalog(&expected)),
        ));
    });
}

pub fn save_workspace(
    endpoint: Endpoint,
    workspace: NativeWorkspace,
    name: String,
    sender: mpsc::Sender<Reply>,
) {
    thread::spawn(move || {
        let _ = sender.send(Reply::Saved(
            endpoint
                .connect()
                .and_then(|mut b| b.save_new(&workspace, &name)),
        ));
    });
}
pub fn rename_workspace(
    endpoint: Endpoint,
    info: SavedInfo,
    name: String,
    sender: mpsc::Sender<Reply>,
) {
    thread::spawn(move || {
        let _ = sender.send(Reply::Renamed(
            endpoint
                .connect()
                .and_then(|mut b| b.rename_saved(&info, &name)),
        ));
    });
}

#[derive(serde::Deserialize)]
struct Definition {
    #[serde(flatten)]
    module: Module,
    contract: Value,
}

/// Identity of the already verified catalog definition. Static metadata is
/// independent of a worker's running PID, but never survives a Host boot or
/// module digest/version/source change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityScope {
    boot_id: String,
    id: String,
    version: String,
    source: String,
    digest: String,
}
impl CapabilityScope {
    pub fn new(boot_id: &str, module: &Module) -> Option<Self> {
        if boot_id.is_empty()
            || module.id == "platform"
            || module.id.is_empty()
            || !module
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            || module.digest.is_empty()
            || module.version.is_empty()
            || !matches!(module.source.as_str(), "official" | "installed")
            || module.unreadable()
        {
            return None;
        }
        Some(Self {
            boot_id: boot_id.into(),
            id: module.id.clone(),
            version: module.version.clone(),
            source: module.source.clone(),
            digest: module.digest.clone(),
        })
    }
    pub fn matches(&self, boot_id: &str, module: &Module) -> bool {
        Self::new(boot_id, module).as_ref() == Some(self)
    }
    pub fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Debug)]
pub struct DeclaredPanel {
    pub name: String,
    pub title: String,
    pub launcher: bool,
}
#[derive(Debug)]
pub struct DeclaredAction {
    pub name: String,
    pub description: String,
    pub effects: Vec<String>,
    pub callers: Option<Vec<String>>,
    pub task: bool,
}
#[derive(Debug)]
pub struct ModuleCapabilities {
    pub panels: Vec<DeclaredPanel>,
    pub actions: Vec<DeclaredAction>,
}
fn metadata_text(value: &str, max: usize) -> String {
    value
        .chars()
        .take(max)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
fn metadata_words(value: &Value) -> Result<Vec<String>, String> {
    let rows = value
        .as_array()
        .filter(|v| v.len() <= 32)
        .ok_or("Invalid declared capability labels")?;
    rows.iter()
        .map(|v| {
            v.as_str()
                .filter(|s| !s.is_empty() && s.len() <= 80)
                .map(|s| metadata_text(s, 80))
                .ok_or_else(|| "Invalid declared label".into())
        })
        .collect()
}
fn project_capabilities(record: &Definition) -> Result<ModuleCapabilities, String> {
    // Never retain action input schemas, output, examples or runtime payloads.
    // Only static descriptions the original Electron detail page exposes.
    if record.contract["module"] != record.module.id || record.module.manifest.panels.len() > 128 {
        return Err("Invalid module capability definition".into());
    }
    let actions = record.contract["actions"]
        .as_object()
        .filter(|v| v.len() <= 1024)
        .ok_or("Invalid declared action list")?;
    let mut projected = Vec::with_capacity(actions.len());
    for (id, action) in actions {
        if id.is_empty() || id.len() > 160 || id.chars().any(char::is_control) {
            return Err("Invalid declared action name".into());
        }
        projected.push(DeclaredAction {
            name: id.clone(),
            description: metadata_text(action["description"].as_str().unwrap_or(""), 600),
            effects: metadata_words(&action["effects"])?,
            callers: action.get("callers").map(metadata_words).transpose()?,
            task: action["task"]
                .as_bool()
                .ok_or("Invalid declared task flag")?,
        });
    }
    projected.sort_by(|a, b| a.name.cmp(&b.name));
    let panels = record
        .module
        .manifest
        .panels
        .iter()
        .map(|(id, panel)| DeclaredPanel {
            name: metadata_text(id, 160),
            title: metadata_text(&panel.title, 200),
            launcher: panel.launcher,
        })
        .collect();
    Ok(ModuleCapabilities {
        panels,
        actions: projected,
    })
}

/// Read-only adapter query, never a module-origin or private route call. The Host stamps the real user origin.
#[derive(Clone, Debug)]
pub struct ModuleRead {
    pub scope: SavedInfo,
    pub module: String,
    pub action: String,
    pub body: Value,
}
#[derive(Clone, Debug)]
pub struct ModuleObservation {
    pub stamp: HostStamp,
    pub module: Module,
    pub data: Value,
    pub other_window: bool,
    pub unsaved: bool,
    pub reconnected: bool,
    pub host_restarted: bool,
}

/// Holds a real user WebSocket for consecutive native adapter reads. Disconnects clear the socket;
/// only verified read actions are eligible for one reconnect/re-read, never writes.
pub struct ModuleSession {
    endpoint: Endpoint,
    bridge: Option<Bridge>,
    previous: Option<HostStamp>,
}
impl ModuleSession {
    pub fn new(endpoint: Endpoint) -> Self {
        Self {
            endpoint,
            bridge: None,
            previous: None,
        }
    }
    pub fn disconnect(&mut self) {
        self.bridge = None;
    }
    pub fn observe(&mut self, request: &ModuleRead) -> Result<ModuleObservation, String> {
        for attempt in 0..2 {
            if self.bridge.is_none() {
                self.bridge = Some(self.endpoint.connect()?);
            }
            let bridge = self.bridge.as_mut().unwrap();
            let stamp = bridge.stamp().clone();
            let prior = self.previous.replace(stamp.clone());
            match bridge.read_module(request) {
                Ok(mut response) => {
                    response.reconnected = prior
                        .as_ref()
                        .is_some_and(|s| s.session_id != stamp.session_id);
                    response.host_restarted =
                        prior.as_ref().is_some_and(|s| s.boot_id != stamp.boot_id);
                    return Ok(response);
                }
                Err(err) => {
                    let lost = err.starts_with("Bridge read failed")
                        || err.starts_with("Bridge send failed")
                        || err == "Host closed the bridge";
                    if lost {
                        self.disconnect();
                    }
                    if !lost || attempt == 1 {
                        return Err(err);
                    }
                }
            }
        }
        Err("Read-only reconnect exhausted".into())
    }
}

#[cfg(test)]
mod save_ack_tests {
    use super::*;
    #[test]
    fn actual_module_receipt_validator_rejects_invalid_ack_fields() {
        let body = json!({"generation":"a".repeat(32),"sequence":2,"op":"commit","operationId":"b".repeat(32),
            "action":"read_chart","chartRevision":7,"confirmed":true});
        let mut good = body.clone();
        good["writeAuthorized"] = json!(false);
        good["data"] = json!({"chartId":"chart-a","revision":7,"document":{"id":"chart-a"}});
        assert!(verify_module_receipt(body.clone(), good.clone(), "chart-a", 7).is_ok());
        for (key, value) in [
            ("generation", json!("c".repeat(32))),
            ("sequence", json!(3)),
            ("operationId", json!("c".repeat(32))),
            ("action", json!("write_chart")),
            ("chartRevision", json!(8)),
            ("confirmed", json!(false)),
            ("writeAuthorized", json!(true)),
            (
                "data",
                json!({"chartId":"chart-b","revision":7,"document":{"id":"chart-a"}}),
            ),
            (
                "data",
                json!({"chartId":"chart-a","revision":8,"document":{"id":"chart-a"}}),
            ),
            (
                "data",
                json!({"chartId":"chart-a","revision":7,"document":{"id":"chart-b"}}),
            ),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            assert!(
                verify_module_receipt(body.clone(), bad, "chart-a", 7).is_err(),
                "{key}"
            );
        }
        let mut extra = good.clone();
        extra["unexpected"] = json!("deny");
        assert!(verify_module_receipt(body.clone(), extra, "chart-a", 7).is_err());
        let mut missing = good;
        missing.as_object_mut().unwrap().remove("data");
        assert!(verify_module_receipt(body, missing, "chart-a", 7).is_err());
    }
}

#[cfg(test)]
mod capability_metadata_tests {
    use super::*;
    fn record() -> Definition {
        serde_json::from_value(json!({"id":"demo","name":"Demo","version":"1.0","description":"fixture",
            "source":"official","enabled":true,"state":"failed","problem":"dependency unavailable","digest":"d1",
            "manifest":{"panels":{"main":{"title":"Main","launcher":true}}},
            "contract":{"module":"demo","actions":{"inspect":{"description":"Static description","effects":["read"],
                "callers":["user"],"task":false,"examples":[{"secret":"DO_NOT_PROJECT"}],
                "input":{"secret":"DO_NOT_PROJECT"},"output":{"secret":"DO_NOT_PROJECT"}}}}})).unwrap()
    }
    #[test]
    fn capability_projection_and_exact_scope() {
        let mut definition = record();
        let key = CapabilityScope::new("boot", &definition.module).unwrap();
        assert!(key.matches("boot", &definition.module));
        assert!(!key.matches("restarted", &definition.module));
        definition.module.digest = "changed".into();
        assert!(!key.matches("boot", &definition.module));
        definition.module.digest = "d1".into();
        definition.module.version = "2.0".into();
        assert!(!key.matches("boot", &definition.module));
        definition.module.version = "1.0".into();
        definition.module.id = "installed:broken".into();
        assert!(CapabilityScope::new("boot", &definition.module).is_none());
        let definition = record();
        let data = project_capabilities(&definition).unwrap();
        assert_eq!(data.panels[0].name, "main");
        assert!(data.panels[0].launcher);
        assert_eq!(data.actions[0].name, "inspect");
        assert_eq!(data.actions[0].effects, vec!["read"]);
        assert_eq!(data.actions[0].callers, Some(vec!["user".into()]));
        assert!(!format!("{data:?}").contains("DO_NOT_PROJECT"));
        let mut bad = record();
        bad.contract["module"] = json!("foreign");
        assert!(project_capabilities(&bad).is_err());
        let mut bad = record();
        bad.contract["actions"]["inspect"]["task"] = json!("false");
        assert!(project_capabilities(&bad).is_err());
    }

    #[test]
    fn existing_bridge_exact_definition_rejects_wrong_digest_and_boot() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (tcp, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(tcp).unwrap();
            ws.send(Message::Text(
                format!(
                    "{}\n",
                    json!({"t":"welcome","session":"s_fixture","bootId":"boot"})
                )
                .into(),
            ))
            .unwrap();
            for digest in ["d1", "foreign"] {
                let request = ws.read().unwrap().into_data();
                let (header, body) = decode(&request).unwrap();
                assert_eq!(header["cap"], "platform.modules.definitions");
                assert_eq!(body, json!({"module":"demo"}));
                let mut response = json!({"id":"demo","name":"Demo","version":"1.0","description":"fixture",
                    "source":"official","enabled":true,"state":"failed","problem":"fixture","digest":digest,
                    "manifest":{"panels":{}},"contract":{"module":"demo","actions":{}}});
                response["pid"] = Value::Null;
                ws.send(Message::Text(
                    format!(
                        "{}\n{}",
                        json!({"t":"result","id":header["id"]}),
                        json!([response])
                    )
                    .into(),
                ))
                .unwrap();
            }
        });
        let mut bridge = Endpoint::new(
            &format!("ws://{address}/ws/bridge"),
            "http://127.0.0.1:5173/",
        )
        .unwrap()
        .connect()
        .unwrap();
        let scope = CapabilityScope::new("boot", &record().module).unwrap();
        let wrong_boot = CapabilityScope::new("wrong-boot", &record().module).unwrap();
        assert!(bridge.module_capabilities(&wrong_boot).is_err()); // no request
        assert!(bridge.module_capabilities(&scope).is_ok());
        assert!(bridge.module_capabilities(&scope).is_err());
        server.join().unwrap();
    }
}

#[cfg(feature = "fixture-native-editor")]
#[path = "fixture_editor.rs"]
pub mod fixture_editor;

#[cfg(feature = "fixture-agent-preview")]
fn agent_metadata_contract(action: &Value) -> bool {
    action["task"] == false
        && !action
            .get("callers")
            .is_some_and(|v| !v.as_array().is_some_and(|a| a.iter().any(|s| s == "user")))
        && action["effectBranches"]["path"] == "operation.op"
        && action["effectBranches"]["branches"]["list_metadata"] == json!({"effects":["read"]})
}

#[cfg(all(test, feature = "fixture-agent-preview"))]
mod agent_metadata_contract_tests {
    use super::*;
    #[test]
    fn only_exact_static_read_branch_is_admitted() {
        let exact = json!({"task":false,"effects":["read","write","delete"],"effectBranches":{"path":"operation.op","branches":{"list_metadata":{"effects":["read"]},"create":{"effects":["write"]}}}});
        assert!(agent_metadata_contract(&exact));
        for (field, value) in [
            ("task", json!(true)),
            ("callers", json!(["ai"])),
            (
                "effectBranches",
                json!({"path":"op","branches":{"list_metadata":{"effects":["read"]}}}),
            ),
            (
                "effectBranches",
                json!({"path":"operation.op","branches":{"list":{"effects":["read"]}}}),
            ),
            (
                "effectBranches",
                json!({"path":"operation.op","branches":{"list_metadata":{"effects":["read","write"]}}}),
            ),
            (
                "effectBranches",
                json!({"path":"operation.op","branches":{"list_metadata":{"effects":["read"],"target":"operation.id"}}}),
            ),
        ] {
            let mut changed = exact.clone();
            changed[field] = value;
            assert!(!agent_metadata_contract(&changed));
        }
    }
}
