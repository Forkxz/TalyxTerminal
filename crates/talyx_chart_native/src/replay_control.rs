//! Local replay request reconciliation: a completed HTTP request is not
//! permission to send a second step while the corresponding stream state
//! and price window are still in transit.
use crate::{controls::Action, feed::Feed};

pub fn is_replay_action(action: &Action) -> bool {
    matches!(
        action,
        Action::ReplayStart { .. } | Action::ReplayStep { .. } | Action::ReplayStop
    )
}
#[derive(Debug)]
pub struct SentReplay {
    action: Action,
    chart_id: String,
    series_id: String,
    old_serial: u64,
    old_at: Option<i64>,
    exact_start: Option<i64>,
    acked: bool,
    sent_at: std::time::Instant,
}
impl SentReplay {
    pub fn review(feed: &Feed, action: &Action) -> Option<Self> {
        if !feed.presentation_current() || feed.partial || !feed.complete_window() {
            return None;
        }
        match action {
            Action::ReplayStart { at } if feed.closed().iter().any(|b| b.time == *at) => {}
            Action::ReplayStep { bars } if *bars > 0 && feed.replay && !feed.replay_end => {}
            Action::ReplayStop if feed.replay => {}
            _ => return None,
        }
        let exact_start = match action {
            Action::ReplayStart { at } => feed
                .closed()
                .iter()
                .find(|b| b.time == *at && b.source_time.is_none())
                .map(|b| b.time),
            _ => None,
        };
        let doc = feed.document.as_ref()?;
        Some(Self {
            action: action.clone(),
            chart_id: doc.id.clone(),
            series_id: doc.series.get("seriesId")?.as_str()?.to_owned(),
            old_serial: feed.replay_state_serial,
            old_at: feed.replay_at,
            exact_start,
            acked: false,
            sent_at: std::time::Instant::now(),
        })
    }
    pub fn waiting_long(&self) -> bool {
        self.sent_at.elapsed() > std::time::Duration::from_secs(65)
    }
    pub fn acknowledge(&mut self, action: &Action) -> bool {
        if self.action != *action || self.acked {
            return false;
        }
        self.acked = true;
        true
    }
    pub fn scope_matches(&self, feed: &Feed) -> bool {
        feed.document.as_ref().is_some_and(|doc| {
            doc.id == self.chart_id
                && doc
                    .series
                    .get("seriesId")
                    .and_then(serde_json::Value::as_str)
                    == Some(self.series_id.as_str())
        })
    }
    pub fn confirmed(&self, feed: &Feed) -> bool {
        if !self.acked
            || !feed.presentation_current()
            || feed.partial
            || !feed.complete_window()
            || feed.replay_state_serial == self.old_serial
        {
            return false;
        }
        if !self.scope_matches(feed) {
            return false;
        }
        match self.action {
            Action::ReplayStart { .. } => {
                feed.replay
                    && feed.replay_at.is_some()
                    && self.exact_start.is_none_or(|at| feed.replay_at == Some(at))
            }
            Action::ReplayStep { .. } => {
                feed.replay
                    && (feed.replay_end
                        || feed
                            .replay_at
                            .zip(self.old_at)
                            .is_some_and(|(now, old)| now > old))
            }
            Action::ReplayStop => !feed.replay,
            _ => false,
        }
    }
}
