//! Native client for Host's /ws/bridge binary envelope + JSON framing.
//! This shell only uses read operations. It never registers itself as the platform's
//! Electron workspace window, saves a layout, or starts a module.
use crate::model::{Catalog, LoadedWorkspace};
use serde_json::{Value, json};
use std::{
    net::{IpAddr, SocketAddr, TcpStream},
    sync::mpsc,
    thread,
    time::Duration,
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
        let mut bridge = Bridge { ws, serial: 0 };
        let (welcome, _) = bridge.receive()?;
        if welcome["t"] != "welcome" || !welcome["session"].is_string() {
            return Err("Host did not send a window welcome".into());
        }
        Ok(bridge)
    }
}

pub struct Bridge {
    ws: WebSocket<TcpStream>,
    serial: u64,
}

enum Query {
    Workspaces,
    Modules,
    Open,
    Load(String),
}
impl Query {
    fn capability(&self) -> (&'static str, Value) {
        match self {
            Self::Workspaces => ("platform.workspace.list", json!({})),
            Self::Modules => ("platform.modules.definitions", json!({})),
            Self::Open => ("platform.workspace.list_open", json!({})),
            Self::Load(id) => ("platform.workspace.load", json!({"snapshotId":id})),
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
        self.serial += 1;
        let id = format!("native-{}", self.serial);
        let (cap, body) = query.capability();
        let frame = format!("{}\n{}", json!({"t":"call","cap":cap,"id":id}), body);
        self.ws
            .send(Message::Binary(frame.into_bytes().into()))
            .map_err(|e| e.to_string())?;
        // No session registration: any unexpected inbound window request is explicitly refused.
        for _ in 0..64 {
            let (header, body) = self.receive()?;
            if header["t"] == "call" {
                let err = json!({"t":"error","id":header["id"],"err":{"code":"unsupported","message":"Native preview does not implement window actions","execution":"not_started","effects":"none"}});
                self.ws
                    .send(Message::Binary(format!("{err}\n").into_bytes().into()))
                    .map_err(|e| e.to_string())?;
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

    pub fn catalog(&mut self) -> Result<Catalog, String> {
        let mut catalog = Catalog {
            workspaces: self.query(Query::Workspaces)?,
            modules: self.query(Query::Modules)?,
            open: self.query(Query::Open)?,
        };
        catalog.normalize();
        Ok(catalog)
    }

    pub fn load(&mut self, snapshot: &str) -> Result<LoadedWorkspace, String> {
        let loaded: LoadedWorkspace = self.query(Query::Load(snapshot.to_owned()))?;
        loaded.validate()?;
        if loaded.info.snapshot_id != snapshot {
            return Err("Host returned a different snapshot".into());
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
}

/// Network calls execute on worker threads; no socket operation on the GUI thread.
pub fn fetch_catalog(endpoint: Endpoint, sender: mpsc::Sender<Reply>) {
    thread::spawn(move || {
        let _ = sender.send(Reply::Catalog(
            endpoint.connect().and_then(|mut b| b.catalog()),
        ));
    });
}

pub fn fetch_workspace(endpoint: Endpoint, snapshot: String, sender: mpsc::Sender<Reply>) {
    thread::spawn(move || {
        let _ = sender.send(Reply::Loaded(
            endpoint.connect().and_then(|mut b| b.load(&snapshot)),
        ));
    });
}
