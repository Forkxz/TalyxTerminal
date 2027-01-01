//! Read-only link to Chart's existing private WebSocket route.
//! The session is provided by the user/host, never printed or saved.
use crate::wire::{self, Message};
use std::{
    io::{BufRead, BufReader, ErrorKind},
    net::{IpAddr, SocketAddr, TcpStream},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::Duration,
};
use tungstenite::{Message as WsMessage, client};
use url::{Host, Url};

pub enum Event {
    Connecting,
    Connected,
    Data(Box<Message>),
    Error(String),
    Disconnected,
    Finished,
}

pub enum Source {
    Fixture(PathBuf),
    Live(Url),
    WorkspaceFixture(PathBuf),
    WorkspaceLive(Url),
}

/// Only the existing loopback Host is allowed; never send a session to an external URL.
pub fn chart_url(
    origin: &str,
    workspace: &str,
    chart_id: &str,
    session: &str,
) -> Result<Url, &'static str> {
    let mut address = Url::parse(origin).map_err(|_| "Invalid Host origin")?;
    if !matches!(address.scheme(), "http" | "ws")
        || !address.username().is_empty()
        || address.password().is_some()
        || address.path() != "/"
        || address.query().is_some()
        || address.fragment().is_some()
        || workspace.is_empty()
        || chart_id.is_empty()
        || session.is_empty()
    {
        return Err("Expected loopback http/ws origin, workspace, chart ID and session");
    }
    match address.host() {
        Some(Host::Ipv4(ip)) if ip.is_loopback() => {}
        Some(Host::Ipv6(ip)) if ip.is_loopback() => {}
        Some(Host::Domain("localhost")) => {}
        _ => return Err("The private Chart route only accepts a loopback Host"),
    }
    address
        .set_scheme("ws")
        .map_err(|_| "Invalid Host scheme")?;
    address
        .path_segments_mut()
        .map_err(|_| "Invalid Host path")?
        .clear()
        .extend(["m", "chart", "streams", "chart", chart_id]);
    address
        .query_pairs_mut()
        .append_pair("talyx-session", session)
        .append_pair("talyx-workspace", workspace);
    Ok(address)
}

/// Exactly the same session and workspace authority as a Chart stream,
/// but no chart id in the workspace stream's route.
pub fn workspace_url(origin: &str, workspace: &str, session: &str) -> Result<Url, &'static str> {
    let mut address = chart_url(origin, workspace, "workspace-route", session)?;
    address
        .path_segments_mut()
        .map_err(|_| "Invalid Host path")?
        .clear()
        .extend(["m", "chart", "streams", "workspace"]);
    Ok(address)
}
fn valid_workspace_route(url: &Url) -> bool {
    if url.scheme() != "ws"
        || url.path() != "/m/chart/streams/workspace"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    let pairs = url.query_pairs().collect::<Vec<_>>();
    pairs.len() == 2
        && ["talyx-session", "talyx-workspace"].iter().all(|key| {
            pairs
                .iter()
                .filter(|(k, v)| k == *key && !v.is_empty())
                .count()
                == 1
        })
}
pub struct Worker {
    pub rx: Receiver<Event>,
    stop: Arc<AtomicBool>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub fn spawn(source: Source) -> Worker {
    let (tx, rx) = mpsc::sync_channel(128);
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    thread::spawn(move || match source {
        Source::Fixture(path) => run_fixture(path, &tx, &cancelled, false),
        Source::Live(url) => run_live(url, &tx, &cancelled, false),
        Source::WorkspaceFixture(path) => run_fixture(path, &tx, &cancelled, true),
        Source::WorkspaceLive(url) => run_live(url, &tx, &cancelled, true),
    });
    Worker { rx, stop }
}
fn run_fixture(path: PathBuf, tx: &SyncSender<Event>, stop: &AtomicBool, workspace: bool) {
    let mut validator = workspace.then(crate::workspace_alerts::WorkspaceAlerts::default);
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(_) => {
            let _ = tx.send(Event::Error("Fixture could not be opened".into()));
            return;
        }
    };
    if tx.send(Event::Connected).is_err() {
        return;
    }
    for line in BufReader::new(file).lines() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(line) = line else {
            let _ = tx.send(Event::Error("Fixture read failed".into()));
            return;
        };
        if line.trim().is_empty() {
            continue;
        }
        match send_frame(tx, line.as_bytes(), &mut validator) {
            FrameOutcome::Continue => {}
            _ => return,
        }
    }
    let _ = tx.send(Event::Finished);
}
enum FrameOutcome {
    Continue,
    Finished,
    Reconnect,
    Stop,
}
fn send_frame(
    tx: &SyncSender<Event>,
    payload: &[u8],
    validator: &mut Option<crate::workspace_alerts::WorkspaceAlerts>,
) -> FrameOutcome {
    let parsed = if validator.is_some() {
        wire::parse_workspace(payload)
    } else {
        wire::parse(payload)
    };
    // The worker also validates ordered state before publishing. A delta
    // before snapshot or rollback cannot leak a stale view into the UI.
    let parsed = parsed.and_then(|message| {
        if let (Some(state), Message::Workspace(frame)) = (validator.as_mut(), &message) {
            state
                .apply(frame.clone())
                .map_err(|_| wire::WireError::InvalidWorkspace)?;
        }
        Ok(message)
    });
    match parsed {
        Ok(Message::End(error)) => {
            if let Some(problem) = error {
                let code = problem
                    .get("code")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown");
                if tx
                    .send(Event::Error(if validator.is_some() {
                        "Workspace stream ended".into()
                    } else {
                        format!("Chart stream ended ({code})")
                    }))
                    .is_err()
                {
                    return FrameOutcome::Stop;
                }
                if matches!(
                    code,
                    "not_found" | "permission_denied" | "invalid_input" | "unauthorized"
                ) {
                    FrameOutcome::Stop
                } else {
                    FrameOutcome::Reconnect
                }
            } else if tx.send(Event::Finished).is_ok() {
                FrameOutcome::Finished
            } else {
                FrameOutcome::Stop
            }
        }
        Ok(message) => {
            if tx.send(Event::Data(Box::new(message))).is_ok() {
                FrameOutcome::Continue
            } else {
                FrameOutcome::Stop
            }
        }
        Err(e) => {
            if tx
                .send(Event::Error(format!("Rejected frame: {e}")))
                .is_ok()
            {
                FrameOutcome::Reconnect
            } else {
                FrameOutcome::Stop
            }
        }
    }
}

fn socket_addr(url: &Url) -> Option<SocketAddr> {
    let ip = match url.host()? {
        Host::Ipv4(ip) if ip.is_loopback() => IpAddr::V4(ip),
        Host::Ipv6(ip) if ip.is_loopback() => IpAddr::V6(ip),
        Host::Domain("localhost") => IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        _ => return None,
    };
    Some(SocketAddr::new(ip, url.port_or_known_default()?))
}
fn run_live(url: Url, tx: &SyncSender<Event>, stop: &AtomicBool, workspace: bool) {
    if workspace && !valid_workspace_route(&url) {
        let _ = tx.send(Event::Error("Invalid private workspace route".into()));
        return;
    }
    let Some(addr) = socket_addr(&url) else {
        let _ = tx.send(Event::Error("Invalid private Host address".into()));
        return;
    };
    let mut delay = 500;
    while !stop.load(Ordering::Relaxed) {
        if tx.send(Event::Connecting).is_err() {
            return;
        }
        let mut terminal = false;
        let mut validator = workspace.then(crate::workspace_alerts::WorkspaceAlerts::default);
        if let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(5)) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let connection = if workspace {
                use tungstenite::protocol::WebSocketConfig;
                tungstenite::client::client_with_config(
                    url.as_str(),
                    stream,
                    Some(
                        WebSocketConfig::default()
                            .max_message_size(Some(crate::workspace_alerts::MAX_WORKSPACE_BYTES))
                            .max_frame_size(Some(crate::workspace_alerts::MAX_WORKSPACE_BYTES)),
                    ),
                )
            } else {
                client(url.as_str(), stream)
            };
            match connection {
                Ok((mut ws, _)) => {
                    if tx.send(Event::Connected).is_err() {
                        return;
                    }
                    while !stop.load(Ordering::Relaxed) {
                        let payload = match ws.read() {
                            Ok(WsMessage::Text(s)) => s.as_bytes().to_vec(),
                            Ok(WsMessage::Binary(b)) => b.to_vec(),
                            Ok(WsMessage::Close(frame)) => {
                                terminal = frame.is_some_and(|f| {
                                    matches!(u16::from(f.code), 4400 | 4401 | 4403 | 4404)
                                });
                                if terminal {
                                    let _ = tx.send(Event::Error(
                                        "Chart access denied or chart not found".into(),
                                    ));
                                }
                                break;
                            }
                            Ok(_) => {
                                let _ = ws.flush();
                                continue;
                            }
                            Err(tungstenite::Error::Io(e))
                                if matches!(
                                    e.kind(),
                                    ErrorKind::WouldBlock | ErrorKind::TimedOut
                                ) =>
                            {
                                continue;
                            }
                            Err(_) => break,
                        };
                        match send_frame(tx, &payload, &mut validator) {
                            FrameOutcome::Continue => delay = 500,
                            FrameOutcome::Finished | FrameOutcome::Stop => return,
                            FrameOutcome::Reconnect => break,
                        }
                    }
                }
                Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(response))) => {
                    terminal = matches!(response.status().as_u16(), 400 | 401 | 403 | 404);
                    if terminal {
                        let _ = tx.send(Event::Error("Chart Host refused the connection".into()));
                    }
                }
                Err(_) => {}
            }
        }
        if terminal || stop.load(Ordering::Relaxed) {
            return;
        }
        if tx.send(Event::Disconnected).is_err() {
            return;
        }
        for _ in 0..delay / 100 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        delay = (delay * 2).min(10_000);
    }
}
