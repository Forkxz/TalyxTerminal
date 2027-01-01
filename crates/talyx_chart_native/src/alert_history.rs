//! Durable, read-only workspace alert log. The Host alone selects stored
//! rows and returns its exclusive timestamp cursor. This state never fires,
//! clears or blends live notifications into historical pages.
use crate::workspace_alerts::{Fired, valid_id};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const PAGE_LIMIT: usize = 100;
pub const MAX_HISTORY: usize = 1_000;
pub const MAX_HISTORY_RESPONSE_BYTES: u64 = 2_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertLogRequest {
    epoch: u64,
    ticket: u64,
    filter: Option<String>,
    before: Option<i64>,
    limit: usize,
}
impl AlertLogRequest {
    pub(crate) fn request(&self) -> Value {
        json!({ "alertId":self.filter, "before":self.before, "limit":self.limit })
    }
    pub fn filter(&self) -> Option<&str> {
        self.filter.as_deref()
    }
    pub fn before(&self) -> Option<i64> {
        self.before
    }
    pub fn limit(&self) -> usize {
        self.limit
    }
}

#[derive(Deserialize)]
struct Page {
    events: Vec<Fired>,
    next: Option<i64>,
}

/// Separate from WorkspaceAlerts::fired; scope is the current verified
/// workspace snapshot epoch of this exact Controls instance. The caller
/// retires it on any workspace invalidation/clear event or filter change.
#[derive(Debug)]
pub struct AlertHistory {
    scope: Option<u64>,
    filter: Option<String>,
    serial: u64,
    pending: Option<AlertLogRequest>,
    events: Vec<Fired>,
    next: Option<i64>,
    loaded: bool,
    capped: bool,
    refresh_hint: bool,
    error: Option<String>,
    page_limit: usize,
}
impl Default for AlertHistory {
    fn default() -> Self {
        Self::new(PAGE_LIMIT).expect("valid default page")
    }
}
impl AlertHistory {
    /// Lower bounded page sizes are useful for an actual original-backend
    /// pagination acceptance fixture. Production uses PAGE_LIMIT.
    pub fn new(page_limit: usize) -> Option<Self> {
        (1..=PAGE_LIMIT).contains(&page_limit).then_some(Self {
            scope: None,
            filter: None,
            serial: 0,
            pending: None,
            events: Vec::new(),
            next: None,
            loaded: false,
            capped: false,
            refresh_hint: false,
            error: None,
            page_limit,
        })
    }
    pub fn bind(&mut self, scope: Option<u64>) {
        if self.scope != scope {
            self.scope = scope;
            self.filter = None;
            self.retire();
        }
    }
    /// Do not imply that a received clear is reflected in a fetched page
    /// until another explicit read. Exact in-flight replies are retired too.
    pub fn retire(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.pending = None;
        self.events.clear();
        self.next = None;
        self.loaded = false;
        self.capped = false;
        self.refresh_hint = false;
        self.error = None;
    }
    pub fn select(&mut self, filter: Option<String>) -> bool {
        if self.scope.is_none() || filter.as_deref().is_some_and(|id| !valid_id(id)) {
            return false;
        }
        if filter != self.filter {
            self.filter = filter;
            self.retire();
        }
        true
    }
    pub fn filter(&self) -> Option<&str> {
        self.filter.as_deref()
    }
    pub fn events(&self) -> &[Fired] {
        &self.events
    }
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn loaded(&self) -> bool {
        self.loaded
    }
    pub fn has_older(&self) -> bool {
        self.next.is_some() && !self.capped
    }
    pub fn capped(&self) -> bool {
        self.capped
    }
    pub fn refresh_hint(&self) -> bool {
        self.refresh_hint
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn live_event(&mut self, event: &Fired) {
        if (self.loaded || self.pending()) && self.filter().is_none_or(|id| id == event.alert_id) {
            self.refresh_hint = true;
        }
    }
    /// Refresh removes the old page immediately; older retains only the
    /// already verified prefix. Nothing is requested automatically.
    pub fn begin(&mut self, older: bool) -> Option<AlertLogRequest> {
        let epoch = self.scope?;
        if self.pending() {
            return None;
        }
        let before = if older {
            if !self.loaded || !self.has_older() {
                return None;
            }
            Some(self.next?)
        } else {
            self.retire();
            None
        };
        let limit = self
            .page_limit
            .min(MAX_HISTORY.saturating_sub(self.events.len()));
        if limit == 0 {
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        let request = AlertLogRequest {
            epoch,
            ticket: self.serial,
            filter: self.filter.clone(),
            before,
            limit,
        };
        self.pending = Some(request.clone());
        self.error = None;
        Some(request)
    }
    /// Ignore late or mismatched responses without modifying the current
    /// selection, pages, or another request. Invalid pages are transactional.
    pub fn receive(&mut self, request: &AlertLogRequest, result: Result<&Value, &str>) -> bool {
        if self.scope != Some(request.epoch) || self.pending.as_ref() != Some(request) {
            return false;
        }
        self.pending = None;
        let validated = match result {
            Ok(raw) => self.validate(request, raw).map_err(|s| s.to_owned()),
            Err(_) => Err("Alert history request failed; refresh or retry manually.".into()),
        };
        match validated {
            Ok(page) => {
                self.events.extend(page.events);
                self.capped = self.events.len() == MAX_HISTORY && page.next.is_some();
                self.next = page.next;
                self.loaded = true;
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }
    fn validate(&self, request: &AlertLogRequest, raw: &Value) -> Result<Page, &'static str> {
        if raw
            .as_object()
            .is_none_or(|obj| !obj.contains_key("next") || !obj.contains_key("events"))
        {
            return Err("Malformed alert history page");
        }
        let page: Page =
            serde_json::from_value(raw.clone()).map_err(|_| "Malformed alert history page")?;
        if page.events.len() > request.limit || self.events.len() + page.events.len() > MAX_HISTORY
        {
            return Err("Alert history page exceeded its requested bound");
        }
        let expected_next = if page.events.len() == request.limit {
            page.events.last().map(|e| e.at)
        } else {
            None
        };
        if page.next != expected_next
            || request
                .before
                .is_some_and(|b| page.next.is_some_and(|n| n >= b))
        {
            return Err("Alert history returned a non-progressing or invalid cursor");
        }
        let mut ids: BTreeSet<&str> = self.events.iter().map(|e| e.id.as_str()).collect();
        let mut prior = self.events.last().map(|e| e.at);
        for event in &page.events {
            if !event.valid()
                || request.filter().is_some_and(|id| id != event.alert_id)
                || request.before.is_some_and(|b| event.at >= b)
                || prior.is_some_and(|p| event.at > p)
                || !ids.insert(event.id.as_str())
            {
                return Err("Alert history page scope, order, or event identity rejected");
            }
            prior = Some(event.at);
        }
        Ok(page)
    }
}
