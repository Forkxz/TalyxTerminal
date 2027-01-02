//! Real original user window transport for the explicit disposable product
//! workspace. Plugin crates own their models and typed intent. This worker
//! alone owns the authenticated original bridge; no provider credentials,
//! generic desktop token, mock registration, retry or second socket owner.
use super::{Bridge, Endpoint, decode};
use crate::model::{Module, SavedInfo};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModuleKey {
    Chart,
    Market,
    Quant,
    Agent,
    Developer,
}
impl ModuleKey {
    pub fn name(self) -> &'static str {
        match self {
            Self::Chart => "chart",
            Self::Market => "market",
            Self::Quant => "quant",
            Self::Agent => "agent",
            Self::Developer => "developer",
        }
    }
    pub const ALL: [Self; 5] = [
        Self::Chart,
        Self::Market,
        Self::Quant,
        Self::Agent,
        Self::Developer,
    ];
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub pid: u32,
    pub digest: String,
}
#[derive(Clone)]
pub struct Binding {
    pub info: SavedInfo,
    pub boot: String,
    pub generation: u64,
    pub modules: BTreeMap<ModuleKey, Identity>,
}
impl Binding {
    fn inventory(modules: &[Module]) -> Result<BTreeMap<ModuleKey, Identity>, String> {
        let mut exact = BTreeMap::new();
        for key in ModuleKey::ALL {
            let mut rows = modules.iter().filter(|m| m.id == key.name());
            let m = rows.next().ok_or("Original product worker missing")?;
            if rows.next().is_some()
                || m.source != "official"
                || !m.enabled
                || m.state != "ready"
                || m.digest.is_empty()
            {
                return Err("Exact official original product worker required".into());
            }
            exact.insert(
                key,
                Identity {
                    pid: m.pid.ok_or("Missing worker identity")?,
                    digest: m.digest.clone(),
                },
            );
        }
        Ok(exact)
    }
    pub fn matches_catalog(&self, boot: &str, modules: &[Module]) -> bool {
        self.boot == boot && Self::inventory(modules).as_ref() == Ok(&self.modules)
    }
    pub fn identity(info: SavedInfo, boot: String, modules: &[Module]) -> Result<Self, String> {
        let exact = Self::inventory(modules)?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let generation = NEXT.fetch_add(1, Ordering::AcqRel);
        if generation == 0 {
            return Err("Product generation exhausted".into());
        }
        Ok(Self {
            info,
            boot,
            generation,
            modules: exact,
        })
    }
}
pub enum Operation {
    Action {
        cap: String,
        body: Value,
    },
    DeveloperReadHandoff {
        cap: String,
        body: Value,
    },
    Private {
        method: String,
        path: String,
        body: Option<Value>,
    },
    Unsupported,
}
pub struct Request {
    pub module: ModuleKey,
    pub id: u64,
    pub generation: u64,
    pub operation: Operation,
}
#[derive(Clone, Copy)]
pub enum HostSettingOperation {
    ReadGlobal,
    ReadWorkspace,
    WriteGlobal(bool),
    WriteWorkspace(bool),
    ResetWorkspace,
}
impl HostSettingOperation {
    pub fn global(self) -> bool {
        matches!(self, Self::ReadGlobal | Self::WriteGlobal(_))
    }
    pub fn writes(self) -> bool {
        matches!(
            self,
            Self::WriteGlobal(_) | Self::WriteWorkspace(_) | Self::ResetWorkspace
        )
    }
}
pub enum Event {
    Ready {
        session: String,
    },
    Reply {
        module: ModuleKey,
        id: u64,
        generation: u64,
        result: Result<Value, Value>,
    },
    HostSettingReply {
        id: u64,
        generation: u64,
        result: Result<Value, Value>,
    },
    HostSettingsChanged,
    DeveloperHandoffReply {
        id: u64,
        generation: u64,
        result: Result<Value, Value>,
    },
    Notice {
        module: ModuleKey,
        name: String,
        value: Value,
    },
    SaveReceipt {
        finish: bool,
        result: Result<Value, Value>,
    },
    Retired(String),
}
enum Command {
    Invoke(Request),
    Setting {
        id: u64,
        generation: u64,
        operation: HostSettingOperation,
    },
    Shown {
        unsaved: bool,
    },
    Save {
        finish: bool,
        body: Value,
    },
    Stop,
}
pub struct Worker {
    tx: mpsc::SyncSender<Command>,
    pub rx: mpsc::Receiver<Event>,
    pub alive: Arc<AtomicBool>,
    heartbeat: Arc<Mutex<Instant>>,
    cancelled: Arc<AtomicBool>,
}
fn failed(code: &str, message: &str, unknown: bool) -> Value {
    json!({"code":code,"message":message,"execution":if unknown{"unknown"}else{"not_started"},
        "effects":if unknown{"may_have_occurred"}else{"none"}})
}
pub fn unavailable(message: &str) -> Value {
    failed("unavailable", message, false)
}
struct Wire {
    bridge: Bridge,
    binding: Binding,
    endpoint: Endpoint,
    events: mpsc::Sender<Event>,
    streams: BTreeMap<String, (Option<ModuleKey>, String)>,
    mounted: bool,
    owner: bool,
}
impl Wire {
    fn scope(&self) -> &str {
        &self.binding.info.workspace_id
    }
    fn send(&mut self, head: Value, body: Value) -> Result<(), Value> {
        self.bridge
            .ws
            .send(Message::Binary(
                format!("{head}\n{body}").into_bytes().into(),
            ))
            .map_err(|_| {
                failed(
                    "connection_lost",
                    "Original native window connection ended",
                    true,
                )
            })
    }
    fn notice(&mut self, head: &Value, body: Value) -> Result<(), Value> {
        match head["t"].as_str() {
            Some("item") => {
                let sub = head["sub"].as_str().unwrap_or("");
                if let Some((module, name)) = self.streams.get(sub) {
                    if module.is_none() && name == "platform.settings.changes" {
                        if body["module"] == "platform"
                            && (body["workspaceId"] == "global"
                                || body["workspaceId"] == self.scope())
                            && body["keys"]
                                .as_array()
                                .is_some_and(|keys| keys.iter().any(|k| k == "themePreset"))
                        {
                            let _ = self.events.send(Event::HostSettingsChanged);
                        }
                    } else if module.is_none() {
                        let rows = body["workspaces"]
                            .as_array()
                            .ok_or_else(|| unavailable("Invalid original window inventory"))?;
                        let actual = rows.iter().find(|r| r["workspaceId"] == self.scope());
                        let counts =
                            json!({"chart":1,"market":1,"quant":1,"agent":1,"developer":1});
                        let matches = actual.is_some_and(|r| {
                            r["sessionId"] == self.bridge.stamp.session_id
                                && r["snapshotId"] == self.binding.info.snapshot_id
                                && r["moduleInstances"] == counts
                        });
                        if self.mounted && !matches {
                            return Err(unavailable("Original workspace window ownership retired"));
                        }
                        self.owner = matches;
                    } else if let Some(module) = *module {
                        let _ = self.events.send(Event::Notice {
                            module,
                            name: name.clone(),
                            value: body,
                        });
                    }
                }
            }
            Some("end") => {
                if self
                    .streams
                    .contains_key(head["sub"].as_str().unwrap_or(""))
                {
                    return Err(unavailable(
                        "Original scoped product subscription ended; reopen workspace",
                    ));
                }
            }
            Some("call") => {
                // We have not registered ourselves as a generic shell and
                // never claim a window command handler we did not implement.
                self.send(json!({"t":"error","id":head["id"],"err":failed("unsupported","Native product window action not yet implemented",false)}),Value::Null)?;
            }
            _ => {}
        }
        Ok(())
    }
    fn request(&mut self, mut head: Value, body: Value) -> Result<Value, Value> {
        self.bridge.serial += 1;
        let id = format!("native-product-{}", self.bridge.serial);
        head["id"] = json!(id);
        head["ws"] = json!(self.scope());
        self.send(head, body)?;
        for _ in 0..256 {
            let (h, v) = self.bridge.receive().map_err(|_| {
                failed(
                    "connection_lost",
                    "Original request receipt unavailable",
                    true,
                )
            })?;
            if h["id"] == id {
                if h["t"] == "result" {
                    return Ok(v);
                }
                if h["t"] == "error" {
                    return Err(h["err"].clone());
                }
            }
            if self.notice(&h, v).is_err() {
                self.owner = false;
                return Err(failed(
                    "connection_lost",
                    "Original native window scope retired after request was sent",
                    true,
                ));
            }
        }
        Err(failed("unavailable", "Original reply bound exceeded", true))
    }
    fn call(&mut self, cap: &str, body: Value) -> Result<Value, Value> {
        self.request(json!({"t":"call","cap":cap}), body)
    }
    fn subscribe(&mut self, module: Option<ModuleKey>, cap: &str) -> Result<(), Value> {
        let id = format!("product-sub-{}", self.streams.len() + 1);
        self.streams.insert(id.clone(), (module, cap.to_owned()));
        self.request(json!({"t":"sub","sub":id,"cap":cap}), json!({}))?;
        Ok(())
    }
    fn shown(&mut self, unsaved: bool) -> Result<(), Value> {
        self.call("platform.workspace.shown",json!({"workspaceId":self.scope(),"moduleInstances":{"chart":1,"market":1,"quant":1,"agent":1,"developer":1},"unsaved":unsaved}))?;
        // Exact actual emitted window inventory is required, not only
        // the original workspace.shown action acknowledgement.
        for _ in 0..32 {
            if self.owner {
                self.mounted = true;
                return Ok(());
            }
            let (h, v) = self
                .bridge
                .receive()
                .map_err(|_| unavailable("Original window inventory receipt unavailable"))?;
            self.notice(&h, v)?;
        }
        Err(unavailable(
            "Actual native mount not confirmed by original Host",
        ))
    }
    fn private(
        &self,
        module: ModuleKey,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, Value> {
        if !matches!(method, "GET" | "POST" | "PUT" | "PATCH" | "DELETE")
            || !path.starts_with('/')
            || path.starts_with("//")
            || path.contains('#')
            || path.len() > 4096
        {
            return Err(failed(
                "invalid_input",
                "Unsupported typed original module route",
                false,
            ));
        }
        let url = format!(
            "http://{}/m/{}{}",
            self.endpoint.socket,
            module.name(),
            path
        );
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .into();
        // Use the exact original authorized native window session. Route
        // secret remains inside the Host's own original private proxy.
        let mut builder = ureq::http::Request::builder()
            .method(method)
            .uri(&url)
            .header("x-talyx-session", &self.bridge.stamp.session_id)
            .header("x-talyx-workspace", self.scope());
        let data = if let Some(v) = body {
            builder = builder.header("content-type", "application/json");
            serde_json::to_vec(&v).map_err(|_| unavailable("Invalid original private body"))?
        } else {
            Vec::new()
        };
        let request = builder
            .body(data)
            .map_err(|_| unavailable("Invalid original private route"))?;
        let result = agent.run(request);
        let mut response = result.map_err(|_| {
            failed(
                "connection_lost",
                "Original private route outcome unknown",
                true,
            )
        })?;
        let status = response.status().as_u16();
        let v: Value = response.body_mut().read_json().map_err(|_| {
            failed(
                "invalid_response",
                "Original private route response unreadable",
                true,
            )
        })?;
        if (200..300).contains(&status) {
            Ok(v)
        } else {
            let error = v.get("error").or_else(|| v.get("detail")).unwrap_or(&v);
            if error.is_object() {
                Err(error.clone())
            } else {
                Err(failed(
                    "unavailable",
                    "Original private route rejected",
                    true,
                ))
            }
        }
    }
    fn save_lifecycle(&self, finish: bool, body: Value) -> Result<Value, Value> {
        if !self.owner {
            return Err(unavailable("Original native product window retired"));
        }
        let path = if finish {
            "native-product-finish"
        } else {
            "native-product-save"
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .into();
        let mut response = agent
            .post(format!(
                "http://{}/_disposable/{}",
                self.endpoint.socket, path
            ))
            .header("x-talyx-session", &self.bridge.stamp.session_id)
            .send_json(body)
            .map_err(|_| {
                failed(
                    "connection_lost",
                    "Original product save outcome unavailable; no retry",
                    true,
                )
            })?;
        let status = response.status().as_u16();
        let v: Value = response.body_mut().read_json().map_err(|_| {
            failed(
                "invalid_response",
                "Original product save receipt unreadable",
                true,
            )
        })?;
        if (200..300).contains(&status) {
            Ok(v)
        } else {
            Err(v
                .get("error")
                .filter(|e| e.is_object())
                .cloned()
                .unwrap_or_else(|| {
                    failed(
                        "unknown",
                        "Original product save refused without exact receipt",
                        true,
                    )
                }))
        }
    }
    fn claim(&mut self, ticket: String) -> Result<(), Value> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(8)))
            .build()
            .into();
        let mut r=agent.post(format!("http://{}/_disposable/native-product-claim",self.endpoint.socket))
            .header("x-talyx-session",&self.bridge.stamp.session_id)
            .send_json(json!({"ticket":ticket,"snapshot":self.binding.info.snapshot_id,"revision":self.binding.info.revision}))
            .map_err(|_|unavailable("Explicit original product launch claim refused"))?;
        let value: Value = r
            .body_mut()
            .read_json()
            .map_err(|_| unavailable("Invalid native product claim receipt"))?;
        let modules = Value::Object(
            self.binding
                .modules
                .iter()
                .map(|(k, v)| (k.name().to_owned(), json!({"pid":v.pid,"digest":v.digest})))
                .collect(),
        );
        if value
            != json!({"workspaceId":self.scope(),"snapshotId":self.binding.info.snapshot_id,"revision":self.binding.info.revision,
            "bootId":self.binding.boot,"modules":modules})
        {
            return Err(unavailable("Original product claim identity mismatch"));
        }
        Ok(())
    }
    fn dispatch(&mut self, r: Request) {
        let handoff = matches!(&r.operation, Operation::DeveloperReadHandoff { .. });
        let result = if !self.owner || r.generation != self.binding.generation {
            Err(unavailable("Native plugin mount retired before sending"))
        } else {
            match r.operation {
                Operation::Action { cap, body } => {
                    if cap.starts_with(&format!("{}.", r.module.name()))
                        || r.module == ModuleKey::Quant
                            && matches!(
                                cap.as_str(),
                                "platform.tasks.get" | "platform.tasks.cancel"
                            )
                    {
                        self.call(&cap, body)
                    } else {
                        Err(failed(
                            "permission_denied",
                            "Typed plugin action scope refused",
                            false,
                        ))
                    }
                }
                Operation::DeveloperReadHandoff { cap, body } => {
                    // Only the explicit module-owned read handoff is eligible
                    // for this separate original user-window authority path.
                    if r.module == ModuleKey::Developer
                        && matches!(
                            cap.as_str(),
                            "platform.modules.definitions"
                                | "platform.ai.catalog"
                                | "platform.ai.guide"
                                | "platform.modules.logs"
                        )
                    {
                        self.call(&cap, body)
                    } else {
                        Err(failed(
                            "permission_denied",
                            "Foreign Developer read handoff",
                            false,
                        ))
                    }
                }
                Operation::Private { method, path, body } => {
                    self.private(r.module, &method, &path, body)
                }
                Operation::Unsupported => Err(failed(
                    "unsupported",
                    "Original compatibility operation is not implemented in this native window",
                    false,
                )),
            }
        };
        let _ = self.events.send(if handoff {
            Event::DeveloperHandoffReply {
                id: r.id,
                generation: r.generation,
                result,
            }
        } else {
            Event::Reply {
                module: r.module,
                id: r.id,
                generation: r.generation,
                result,
            }
        });
    }
    fn dispatch_setting(&mut self, id: u64, generation: u64, operation: HostSettingOperation) {
        let result = if !self.owner || generation != self.binding.generation {
            Err(unavailable(
                "Original appearance scope retired before request",
            ))
        } else {
            let scope = if operation.global() {
                "global".to_owned()
            } else {
                self.scope().to_owned()
            };
            let (cap, body) = match operation {
                HostSettingOperation::ReadGlobal | HostSettingOperation::ReadWorkspace => (
                    "platform.settings.read",
                    json!({"module":"platform","workspaceId":scope,"keys":["themePreset"]}),
                ),
                HostSettingOperation::WriteGlobal(light)
                | HostSettingOperation::WriteWorkspace(light) => (
                    "platform.settings.write",
                    json!({"module":"platform","workspaceId":scope,"values":{"themePreset":if light{"light"}else{"dark"}}}),
                ),
                HostSettingOperation::ResetWorkspace => (
                    "platform.settings.reset",
                    json!({"module":"platform","workspaceId":scope,"keys":["themePreset"]}),
                ),
            };
            self.call(cap, body)
        };
        let _ = self.events.send(Event::HostSettingReply {
            id,
            generation,
            result,
        });
    }
    fn poll(&mut self) -> Result<(), Value> {
        match self.bridge.ws.read() {
            Ok(Message::Binary(bytes)) => {
                let (h, v) =
                    decode(&bytes).map_err(|_| unavailable("Original event frame malformed"))?;
                self.notice(&h, v)
            }
            Ok(Message::Text(text)) => {
                let (h, v) = decode(text.as_bytes())
                    .map_err(|_| unavailable("Original event frame malformed"))?;
                self.notice(&h, v)
            }
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {
                let _ = self.bridge.ws.flush();
                Ok(())
            }
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(())
            }
            _ => Err(unavailable("Original product window closed")),
        }
    }
}
impl Worker {
    pub fn start(endpoint: Endpoint, binding: Binding, ticket: String, unsaved: bool) -> Self {
        let (tx, commands) = mpsc::sync_channel(128);
        let (events, rx) = mpsc::channel();
        let alive = Arc::new(AtomicBool::new(false));
        let active = alive.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let heartbeat = Arc::new(Mutex::new(Instant::now()));
        let last = heartbeat.clone();
        thread::spawn(move || {
            let result = (|| {
                let bridge = endpoint
                    .connect()
                    .map_err(|_| unavailable("Original Host unavailable"))?;
                if bridge.stamp.boot_id != binding.boot {
                    return Err(unavailable("Original Host boot changed"));
                }
                let mut wire = Wire {
                    bridge,
                    binding,
                    endpoint,
                    events: events.clone(),
                    streams: BTreeMap::new(),
                    mounted: false,
                    owner: false,
                };
                if stop.load(Ordering::Acquire) {
                    return Err(unavailable("Native presentation retired before claim"));
                }
                wire.claim(ticket)?;
                wire.subscribe(None, "platform.workspace.windows")?;
                if stop.load(Ordering::Acquire) {
                    return Err(unavailable("Native presentation retired before showing"));
                }
                wire.shown(unsaved)?;
                wire.subscribe(None, "platform.settings.changes")?;
                for (module, names) in [
                    (
                        ModuleKey::Agent,
                        &[
                            "agent.conversation_changed",
                            "agent.bots_changed",
                            "agent.settings_changed",
                        ][..],
                    ),
                    (
                        ModuleKey::Developer,
                        &["developer.document_changed", "developer.projects_changed"][..],
                    ),
                    (
                        ModuleKey::Quant,
                        &[
                            "quant.object_changed",
                            "quant.object_run_changed",
                            "quant.research_completed",
                            "quant.library_changed",
                            "quant.packages_changed",
                            "quant.optional_packages_changed",
                            "quant.research_lists_changed",
                        ][..],
                    ),
                ] {
                    for name in names {
                        wire.subscribe(Some(module), name)?
                    }
                }
                wire.bridge
                    .ws
                    .get_mut()
                    .set_read_timeout(Some(Duration::from_millis(100)))
                    .map_err(|_| unavailable("Original window receive timeout unavailable"))?;
                active.store(true, Ordering::Release);
                let _ = events.send(Event::Ready {
                    session: wire.bridge.stamp.session_id.clone(),
                });
                while !stop.load(Ordering::Acquire)
                    && last
                        .lock()
                        .ok()
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(4))
                {
                    match commands.try_recv() {
                        Ok(Command::Stop) | Err(mpsc::TryRecvError::Disconnected) => break,
                        Ok(Command::Shown { unsaved }) => {
                            wire.bridge
                                .ws
                                .get_mut()
                                .set_read_timeout(Some(Duration::from_secs(5)))
                                .ok();
                            wire.shown(unsaved)?;
                            wire.bridge
                                .ws
                                .get_mut()
                                .set_read_timeout(Some(Duration::from_millis(100)))
                                .ok();
                        }
                        Ok(Command::Save { finish, body }) => {
                            let discard = finish && body["discard"] == true;
                            let result = wire.save_lifecycle(finish, body);
                            let _ = events.send(Event::SaveReceipt { finish, result });
                            // Explicit original workspace close removes
                            // our old window. Retire this exact connection
                            // before any subsequent command can be sent.
                            if discard {
                                break;
                            }
                        }
                        Ok(Command::Setting {
                            id,
                            generation,
                            operation,
                        }) => {
                            wire.bridge
                                .ws
                                .get_mut()
                                .set_read_timeout(Some(Duration::from_secs(5)))
                                .ok();
                            wire.dispatch_setting(id, generation, operation);
                            wire.bridge
                                .ws
                                .get_mut()
                                .set_read_timeout(Some(Duration::from_millis(100)))
                                .ok();
                        }
                        Ok(Command::Invoke(request)) => {
                            wire.bridge
                                .ws
                                .get_mut()
                                .set_read_timeout(Some(Duration::from_secs(5)))
                                .ok();
                            wire.dispatch(request);
                            wire.bridge
                                .ws
                                .get_mut()
                                .set_read_timeout(Some(Duration::from_millis(100)))
                                .ok();
                        }
                        Err(mpsc::TryRecvError::Empty) => wire.poll()?,
                    }
                }
                let _ = wire.bridge.ws.close(None);
                Ok::<(), Value>(())
            })();
            active.store(false, Ordering::Release);
            let _ = events.send(Event::Retired(
                result
                    .err()
                    .and_then(|e| e["message"].as_str().map(str::to_owned))
                    .unwrap_or("Original native product window retired".into()),
            ));
        });
        Self {
            tx,
            rx,
            alive,
            heartbeat,
            cancelled,
        }
    }
    pub fn presented(&self) {
        if let Ok(mut last) = self.heartbeat.lock() {
            *last = Instant::now();
        }
    }
    pub fn setting(&self, id: u64, generation: u64, operation: HostSettingOperation) -> bool {
        self.alive.load(Ordering::Acquire)
            && self
                .tx
                .try_send(Command::Setting {
                    id,
                    generation,
                    operation,
                })
                .is_ok()
    }
    pub fn send(&self, r: Request) -> Result<(), Request> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(r);
        }
        self.tx.try_send(Command::Invoke(r)).map_err(|e| match e {
            mpsc::TrySendError::Full(Command::Invoke(r))
            | mpsc::TrySendError::Disconnected(Command::Invoke(r)) => r,
            _ => unreachable!(),
        })
    }
    pub fn save(&self, finish: bool, body: Value) -> bool {
        self.alive.load(Ordering::Acquire)
            && self.tx.try_send(Command::Save { finish, body }).is_ok()
    }
    pub fn shown(&self, unsaved: bool) {
        let _ = self.tx.try_send(Command::Shown { unsaved });
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        self.alive.store(false, Ordering::Release);
        let _ = self.tx.try_send(Command::Stop);
    }
}
