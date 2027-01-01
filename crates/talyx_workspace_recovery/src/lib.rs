//! Workspace recovery decision protocol, independent of UI, Chart, Market,
//! file paths, OS locks, databases and any authorization to write.
//!
//! V1 input comes from an independently authorized, stopped-profile original
//! Host executor which has validated DirtyIntent and exact raw image equality.
//! This core checks canonical participant markers and decides only a bounded
//! recovery action. It does not issue, execute, retry or release an operation.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg(target_os = "linux")]
pub mod linux_scope;

pub const MAX_MARKER: usize = 4096;
pub const MAX_REQUEST: usize = 64 * 1024;

type Result<T> = std::result::Result<T, &'static str>;

pub fn sha256(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

// Marker bodies contain only integers and strings. Sorting via Value's
// BTreeMap preserves original Python orjson OPT_SORT_KEYS byte semantics.
// This is NOT a general canonicalizer for arbitrary floating-point snapshots.
fn canonical<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let value = serde_json::to_value(value).map_err(|_| "Invalid JSON value")?;
    serde_json::to_vec(&value).map_err(|_| "Invalid JSON encoding")
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum MarkerPhase {
    Pending,
    Committed,
    Aborted,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkerBody {
    pub version: u32,
    pub transaction: String,
    pub workspace: String,
    pub snapshot: String,
    pub intent_hash: String,
    pub boot: String,
    pub pid: u64,
    pub digest: String,
    pub owner: String,
    pub module: String,
    pub phase: MarkerPhase,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MarkerEnvelope {
    body: MarkerBody,
    checksum: String,
}

fn lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl MarkerBody {
    fn validate(&self) -> Result<()> {
        if self.version != 1
            || ![&self.transaction, &self.snapshot, &self.owner, &self.module]
                .iter()
                .all(|s| lower_hex(s, 32))
            || !lower_hex(&self.intent_hash, 64)
            || self.pid == 0
            || ![&self.workspace, &self.boot, &self.digest]
                .iter()
                .all(|s| (1..=160).contains(&s.chars().count()))
        {
            return Err("Invalid durable marker identity");
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let encoded = canonical(&MarkerEnvelope {
            body: self.clone(),
            checksum: sha256(&canonical(self)?),
        })?;
        if encoded.is_empty() || encoded.len() > MAX_MARKER {
            return Err("Durable marker size");
        }
        Ok(encoded)
    }

    pub fn decode(raw: &[u8]) -> Result<Self> {
        if raw.is_empty() || raw.len() > MAX_MARKER {
            return Err("Durable marker size");
        }
        let env: MarkerEnvelope =
            serde_json::from_slice(raw).map_err(|_| "Durable marker JSON/schema")?;
        let body = env.body;
        body.validate()?;
        // Exact canonical bytes also rule out duplicate/unknown fields,
        // integer aliases, whitespace, alternate escape forms and bad checksum.
        if body.encode()? != raw {
            return Err("Noncanonical or corrupt durable marker");
        }
        Ok(body)
    }

    fn with_phase(&self, phase: MarkerPhase) -> Self {
        let mut result = self.clone();
        result.phase = phase;
        result
    }

    fn same_identity(&self, other: &Self) -> bool {
        self == &other.with_phase(self.phase)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum JournalPhase {
    Prepared,
    Database,
    Snapshot,
    Committed,
    AbortRequested,
    Aborted,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ImageRelation {
    Old,
    New,
    Conflict,
}

/// Exact comparisons are provided by the original executor under its real
/// profile lock. No file/DB paths, credentials or recovery bearer go to Rust.
/// Marker fields are the original canonical marker bytes as UTF-8 strings.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoveryRequest {
    pub version: u32,
    pub phase: JournalPhase,
    pub expected: String,
    pub host: Option<String>,
    pub ledger: Option<String>,
    pub receipt: Option<String>,
    pub snapshot_relation: ImageRelation,
    pub rows_relation: ImageRelation,
    pub edit_matches: bool,
    pub decision: Option<Value>,
    pub plan: Option<Value>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RecoveryDecision {
    AbortUnapplied,
    CompensateOld,
    FinishAbortOld,
    FinalizeCommit,
    RetainCommit,
    RetainAbort,
    Conflict,
}

fn decode_marker(raw: &Option<String>) -> Result<Option<MarkerBody>> {
    raw.as_deref()
        .map(|s| MarkerBody::decode(s.as_bytes()))
        .transpose()
}

/// Implements the original native dirty-save recovery classifier. All full
/// historical identities must match; matching current images alone cannot
/// prove authorship. An ambiguous post-replace predecision remains fenced.
pub fn classify(r: &RecoveryRequest) -> Result<RecoveryDecision> {
    use ImageRelation::*;
    use JournalPhase as J;
    use MarkerPhase as M;
    use RecoveryDecision as D;
    if r.version != 1 {
        return Err("Unsupported request version");
    }
    let expected = MarkerBody::decode(r.expected.as_bytes())?;
    if expected.phase != M::Pending {
        return Err("Expected pending marker identity");
    }
    let h = decode_marker(&r.host)?;
    let l = decode_marker(&r.ledger)?;
    let receipt = decode_marker(&r.receipt)?;
    let actual = [&h, &l, &receipt];
    if !r.edit_matches
        || r.snapshot_relation == Conflict
        || r.rows_relation == Conflict
        || actual
            .iter()
            .any(|m| m.as_ref().is_some_and(|m| !expected.same_identity(m)))
    {
        return Ok(D::Conflict);
    }
    let decision = match &r.decision {
        None => None,
        Some(value) => {
            if value.get("transaction").and_then(Value::as_str)
                != Some(expected.transaction.as_str())
                || value.get("intentHash").and_then(Value::as_str)
                    != Some(expected.intent_hash.as_str())
            {
                return Ok(D::Conflict);
            }
            match value.get("decision").and_then(Value::as_str) {
                Some(kind @ ("commit" | "abort")) => Some(kind),
                _ => return Ok(D::Conflict),
            }
        }
    };
    let old = r.snapshot_relation == Old;
    let before = r.rows_relation == Old;
    let receipt_phase = receipt.as_ref().map(|m| m.phase);
    let contains = |phase| {
        actual
            .iter()
            .any(|m| m.as_ref().is_some_and(|m| m.phase == phase))
    };
    let all = |allowed: &[M]| {
        actual
            .iter()
            .all(|m| m.as_ref().is_none_or(|m| allowed.contains(&m.phase)))
    };
    let exact_pending = |m: &Option<MarkerBody>| m.as_ref() == Some(&expected);

    if r.phase == J::Committed {
        if old
            || before
            || !matches!(receipt_phase, Some(M::Pending | M::Committed))
            || contains(M::Aborted)
            || decision == Some("abort")
            || h.is_none()
            || l.is_none()
        {
            return Ok(D::Conflict);
        }
        return Ok(if receipt_phase == Some(M::Pending) {
            D::FinalizeCommit
        } else {
            D::RetainCommit
        });
    }
    if r.phase == J::Aborted {
        if !old
            || !before
            || receipt_phase != Some(M::Aborted)
            || contains(M::Committed)
            || decision == Some("commit")
            || h.is_none()
            || l.is_none()
        {
            return Ok(D::Conflict);
        }
        return Ok(D::RetainAbort);
    }
    if contains(M::Committed) || decision == Some("commit") {
        return Ok(D::Conflict);
    }
    match r.phase {
        J::Prepared if old => {
            if receipt.is_none() && before && all(&[M::Pending]) {
                return Ok(D::AbortUnapplied);
            }
            if !before && exact_pending(&receipt) && exact_pending(&h) && exact_pending(&l) {
                return Ok(D::CompensateOld);
            }
        }
        J::Database
            if old
                && !before
                && exact_pending(&receipt)
                && exact_pending(&h)
                && exact_pending(&l) =>
        {
            return Ok(D::CompensateOld);
        }
        J::AbortRequested if old => {
            let unapplied = r.plan.as_ref()
                == Some(&json!({
                    "transaction":expected.transaction,
                    "intentHash":expected.intent_hash,
                    "sourcePhase":"prepared",
                    "kind":"abort-unapplied",
                }));
            if receipt.is_none() && before && unapplied && all(&[M::Pending]) {
                return Ok(D::AbortUnapplied);
            }
            if h.is_none() || l.is_none() {
                return Ok(D::Conflict);
            }
            if !before && exact_pending(&receipt) && all(&[M::Pending]) {
                return Ok(D::CompensateOld);
            }
            if before && receipt_phase == Some(M::Aborted) && all(&[M::Pending, M::Aborted]) {
                return Ok(D::FinishAbortOld);
            }
        }
        // Snapshot phase is deliberately not automatically compensated.
        _ => {}
    }
    Ok(D::Conflict)
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoveryResponse {
    pub version: u32,
    pub request_sha256: String,
    pub decision: RecoveryDecision,
}

/// Strict single-request wire API. No implicit fields, duplicates or trailing
/// bytes. Canonical requests contain typed comparison facts, not chart images.
pub fn decide_bytes(raw: &[u8]) -> Result<RecoveryResponse> {
    if raw.is_empty() || raw.len() > MAX_REQUEST {
        return Err("Recovery request size");
    }
    let request: RecoveryRequest =
        serde_json::from_slice(raw).map_err(|_| "Recovery request JSON/schema")?;
    if canonical(&request)? != raw {
        return Err("Noncanonical recovery request");
    }
    Ok(RecoveryResponse {
        version: 1,
        request_sha256: sha256(raw),
        decision: classify(&request)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn marker() -> MarkerBody {
        MarkerBody {
            version: 1,
            transaction: "1".repeat(32),
            workspace: "工作区\n\\🚀".into(),
            snapshot: "2".repeat(32),
            intent_hash: "3".repeat(64),
            boot: "boot".into(),
            pid: 42,
            digest: "worker".into(),
            owner: "4".repeat(32),
            module: "5".repeat(32),
            phase: MarkerPhase::Pending,
        }
    }
    fn encoded(m: &MarkerBody) -> String {
        String::from_utf8(m.encode().unwrap()).unwrap()
    }
    fn request() -> RecoveryRequest {
        let m = encoded(&marker());
        RecoveryRequest {
            version: 1,
            phase: JournalPhase::Prepared,
            expected: m.clone(),
            host: Some(m),
            ledger: None,
            receipt: None,
            snapshot_relation: ImageRelation::Old,
            rows_relation: ImageRelation::Old,
            edit_matches: true,
            decision: None,
            plan: None,
        }
    }
    #[test]
    fn strict_marker_codec_and_schema() {
        let m = marker();
        let raw = m.encode().unwrap();
        assert_eq!(MarkerBody::decode(&raw).unwrap(), m);
        let mut spaced = raw.clone();
        spaced.push(b' ');
        assert!(MarkerBody::decode(&spaced).is_err());
        let mut corrupt = raw.clone();
        corrupt[10] ^= 1;
        assert!(MarkerBody::decode(&corrupt).is_err());
        let mut invalid = m.clone();
        invalid.owner = "A".repeat(32);
        assert!(invalid.encode().is_err());
        invalid = m.clone();
        invalid.pid = 0;
        assert!(invalid.encode().is_err());
        invalid = m.clone();
        invalid.workspace = "龙".repeat(161);
        assert!(invalid.encode().is_err());
    }
    #[test]
    fn strict_request_echo_and_missing_fields() {
        let r = request();
        let raw = canonical(&r).unwrap();
        let response = decide_bytes(&raw).unwrap();
        assert_eq!(response.decision, RecoveryDecision::AbortUnapplied);
        assert_eq!(response.request_sha256, sha256(&raw));
        let mut value = serde_json::to_value(&r).unwrap();
        value.as_object_mut().unwrap().remove("ledger");
        assert!(decide_bytes(&canonical(&value).unwrap()).is_err());
        assert!(decide_bytes(&vec![b' '; MAX_REQUEST + 1]).is_err());
    }
    #[test]
    fn valid_same_image_does_not_replace_missing_identity() {
        let mut r = request();
        r.phase = JournalPhase::Database;
        r.rows_relation = ImageRelation::New;
        assert_eq!(classify(&r).unwrap(), RecoveryDecision::Conflict);
        let m = marker();
        r.ledger = Some(encoded(&m));
        r.receipt = Some(encoded(&m));
        assert_eq!(classify(&r).unwrap(), RecoveryDecision::CompensateOld);
        r.snapshot_relation = ImageRelation::New;
        assert_eq!(classify(&r).unwrap(), RecoveryDecision::Conflict);
        r.phase = JournalPhase::Snapshot;
        assert_eq!(classify(&r).unwrap(), RecoveryDecision::Conflict);
        r.phase = JournalPhase::Committed;
        assert_eq!(classify(&r).unwrap(), RecoveryDecision::FinalizeCommit);
        let mut foreign = m.clone();
        foreign.pid += 1;
        r.receipt = Some(encoded(&foreign));
        assert_eq!(classify(&r).unwrap(), RecoveryDecision::Conflict);
    }
    #[test]
    fn interrupted_unapplied_abort_requires_exact_plan() {
        let mut r = request();
        r.phase = JournalPhase::AbortRequested;
        assert_eq!(classify(&r).unwrap(), RecoveryDecision::Conflict);
        let m = marker();
        r.plan = Some(
            json!({"transaction":m.transaction,"intentHash":m.intent_hash,
            "sourcePhase":"prepared","kind":"abort-unapplied"}),
        );
        assert_eq!(classify(&r).unwrap(), RecoveryDecision::AbortUnapplied);
    }
}
