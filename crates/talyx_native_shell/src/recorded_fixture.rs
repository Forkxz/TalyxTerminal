//! Explicit disposable fixture transport. Not compiled into default Shell.
//! One immutable historical page, no generic bridge or provider DTO parsing.
use crate::{bridge::Endpoint, chart_canvas::CanvasRequest};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};
use talyx_chart_native::{
    feed::Feed,
    orderbook_view::{Cache, Envelope},
    wire::Document,
};
use url::Url;

#[derive(Clone)]
pub struct FixtureConfig {
    grant_file: PathBuf,
    report_file: PathBuf,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    token: String,
    request: Value,
}
pub struct Page {
    pub scope: Value,
    pub data: Value,
}
impl FixtureConfig {
    pub fn new(path: &Path) -> Result<Self, String> {
        if std::env::var("TALYX_NATIVE_DISPOSABLE_MARKET").as_deref() != Ok("yes") {
            return Err("Explicit disposable Market fixture required".into());
        }
        let parent = path
            .parent()
            .ok_or("Missing fixture directory")?
            .canonicalize()
            .map_err(|_| "Missing fixture directory")?;
        if !path.is_absolute()
            || path.file_name().and_then(|s| s.to_str()) != Some("recorded-grant.json")
            || !parent.components().any(|p| {
                p.as_os_str()
                    .to_str()
                    .is_some_and(|v| v.starts_with("talyx-native-market-"))
            })
        {
            return Err("Only the fresh disposable fixture grant path is accepted".into());
        }
        Ok(Self {
            grant_file: parent.join("recorded-grant.json"),
            report_file: parent.join("recorded-report.json"),
        })
    }
    pub(crate) fn start_read(
        &self,
        endpoint: Endpoint,
        request: CanvasRequest,
        session: String,
        doc: Document,
        revision: u64,
        stop: Arc<AtomicBool>,
    ) -> Receiver<Result<Page, String>> {
        let (tx, rx) = mpsc::channel();
        let config = self.clone();
        thread::spawn(move || {
            let result = config.read(&endpoint, &request, &session, &doc, revision, &stop);
            if !stop.load(Ordering::Relaxed) {
                let _ = tx.send(result);
            }
        });
        rx
    }
    fn read(
        &self,
        endpoint: &Endpoint,
        request: &CanvasRequest,
        session: &str,
        doc: &Document,
        rev: u64,
        stop: &AtomicBool,
    ) -> Result<Page, String> {
        let until = Instant::now() + Duration::from_secs(20);
        while !self.grant_file.exists() {
            if stop.load(Ordering::Relaxed) || Instant::now() >= until {
                return Err("Recorded fixture grant unavailable".into());
            }
            thread::sleep(Duration::from_millis(50));
        }
        let metadata =
            fs::symlink_metadata(&self.grant_file).map_err(|_| "Fixture grant unavailable")?;
        if !metadata.is_file() || metadata.len() > 8192 {
            return Err("Fixture grant invalid".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err("Fixture grant permissions invalid".into());
            }
        }
        let file = fs::File::open(&self.grant_file).map_err(|_| "Fixture grant unavailable")?;
        let mut bytes = Vec::new();
        file.take(8193)
            .read_to_end(&mut bytes)
            .map_err(|_| "Fixture grant unreadable")?;
        if bytes.len() > 8192 {
            return Err("Fixture grant too large".into());
        }
        let grant: Grant = serde_json::from_slice(&bytes).map_err(|_| "Fixture grant invalid")?;
        let scope = &grant.request["scope"];
        let range = &grant.request["range"];
        let s = &scope["orderBookSeries"];
        let bounded = range["start"]
            .as_str()
            .zip(range["end"].as_str())
            .and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?)))
            .is_some_and(|(a, b)| b > a && b - a < 120_000_000_000);
        if grant.token.is_empty()
            || grant.token.len() > 128
            || !grant.token.is_ascii()
            || grant.request["operation"] != "recorded_order_book"
            || range["limit"] != 2
            || range["fill"] != "none"
            || !bounded
            || scope["workspaceId"] != request.scope.workspace_id
            || scope["snapshotId"] != request.scope.snapshot_id
            || scope["snapshotRevision"] != request.scope.revision
            || scope["chartId"] != request.chart_id
            || scope["chartRevision"] != rev
            || request.expected_revision != Some(rev)
            || scope["bootId"] != request.boot_id
            || scope["session"] != session
            || scope["chartPid"] != request.pid
            || scope["chartDigest"] != request.digest
            || scope["instrumentId"] != doc.instrument["instrumentId"]
            || scope["chartSeriesId"] != doc.series["seriesId"]
            || scope["chartTimeframe"] != doc.series["timeframe"]
            || scope["chartPriceBasis"] != doc.series["priceBasis"]
            || scope["chartAdjustment"] != doc.series["adjustment"]
            || s["instrumentId"] != scope["instrumentId"]
            || s["capability"] != "order_book"
            || s["sessionScope"] != doc.series["sessionScope"]
        {
            return Err("Recorded fixture grant scope mismatch".into());
        }
        let mut url = Url::parse(&endpoint.chart_origin()).map_err(|_| "Invalid fixture Host")?;
        if url.scheme() == "ws" {
            url.set_scheme("http")
                .map_err(|_| "Invalid fixture Host scheme")?;
        }
        if url.scheme() != "http" || url.host_str() != Some("127.0.0.1") || url.port().is_none() {
            return Err("Invalid fixture Host".into());
        }
        url.set_path("/__fixture__/native-market-history");
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(18)))
            .build()
            .into();
        if stop.load(Ordering::Relaxed) {
            return Err("Recorded fixture cancelled".into());
        }
        // No Origin, no other route, no generic capability, no desktop token.
        let mut response = agent
            .post(url.as_str())
            .header("Authorization", &format!("Bearer {}", grant.token))
            .send_json(&grant.request)
            .map_err(|_| "Recorded fixture request failed")?;
        if response.status().as_u16() != 200 || stop.load(Ordering::Relaxed) {
            return Err("Recorded fixture read refused or retired".into());
        }
        let raw = response
            .body_mut()
            .with_config()
            .limit(128 * 1024)
            .read_to_vec()
            .map_err(|_| "Recorded fixture response invalid")?;
        let mut response: Value =
            serde_json::from_slice(&raw).map_err(|_| "Recorded fixture response invalid")?;
        if response["operation"] != "recorded_order_book"
            || response["scope"] != *scope
            || response.get("data").is_none()
        {
            return Err("Recorded fixture receipt scope mismatch".into());
        }
        Ok(Page {
            scope: response["scope"].take(),
            data: response["data"].take(),
        })
    }
    /// Test observability only, no token or raw Market payload is written.
    pub(crate) fn report(
        &self,
        state: &str,
        generation: u32,
        feed: &Feed,
        cache: &Cache,
        canonical: bool,
    ) {
        let data = json!({"state":state,"generation":generation,"loaded":feed.loaded,"closedBars":feed.closed().len(),
            "chartRevision":feed.revision,"cacheRecords":cache.records.len(),
            "recordedVisible":cache.latest_recorded(feed).is_some(),"liveBook":cache.latest(feed).is_some(),
            "canonicalWidgetRows":canonical});
        let tmp = self.report_file.with_extension("tmp");
        if fs::write(&tmp, data.to_string()).is_ok() {
            let _ = fs::rename(tmp, &self.report_file);
        }
    }
}

impl Page {
    /// Pass the original provider page unaltered to the shared reader. The
    /// adapter synthesizes only its transport envelope, not any quote/level.
    pub(crate) fn cache(self, feed: &Feed, generation: u32) -> Result<Cache, String> {
        let scope = json!({"chartId":self.scope["chartId"],"instrumentId":self.scope["instrumentId"],
            "chartSeriesId":self.scope["chartSeriesId"],"chartTimeframe":self.scope["chartTimeframe"],
            "sessionScope":self.scope["orderBookSeries"]["sessionScope"],"orderBookSeries":self.scope["orderBookSeries"],
            "historical":true,"live":false,"replayCutoff":null,"dom":true});
        let mut cache = Cache::default();
        for (kind, payload) in [("reset", Value::Null), ("history", self.data)] {
            let envelope: Envelope = serde_json::from_value(
                json!({"generation":generation,"scope":scope,"kind":kind,"payload":payload}),
            )
            .map_err(|_| "Recorded fixture envelope invalid")?;
            cache
                .apply(feed, envelope)
                .map_err(|_| "Recorded fixture cache rejected")?;
        }
        Ok(cache)
    }
}
