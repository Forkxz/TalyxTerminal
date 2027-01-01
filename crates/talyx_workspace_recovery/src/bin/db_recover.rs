//! Bounded stopped-profile same-DB recovery transaction. No caller SQL,
//! current-document mutation, live Chart business logic or generic paths.
#[cfg(target_os = "linux")]
mod linux {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
    use serde::{Deserialize, Serialize};
    use serde_json::Value;
    use std::{
        ffi::CString,
        fs,
        io::{self, Read, Write},
        os::{
            fd::AsRawFd,
            unix::fs::{MetadataExt, OpenOptionsExt},
        },
        path::Path,
        time::Duration,
    };
    use talyx_workspace_recovery::{
        MarkerBody, MarkerPhase,
        linux_scope::{DisposableDirectory, inherited_lock, owned_directory},
        sha256,
    };
    const MAX_REQUEST: usize = 32 * 1024 * 1024;
    const MAX_EDIT: usize = 128 * 1024;
    type Result<T> = std::result::Result<T, &'static str>;
    #[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
    #[serde(rename_all = "kebab-case")]
    enum Action {
        AbortUnapplied,
        CompensateOld,
        FinalizeCommit,
        RetireCommit,
        RetireAbort,
        UnlinkLedgerCommit,
        UnlinkLedgerAbort,
        SyncLedgerCommit,
        SyncLedgerAbort,
    }
    impl Action {
        fn retirement(self) -> bool {
            matches!(
                self,
                Self::RetireCommit
                    | Self::RetireAbort
                    | Self::UnlinkLedgerCommit
                    | Self::UnlinkLedgerAbort
                    | Self::SyncLedgerCommit
                    | Self::SyncLedgerAbort
            )
        }
        fn ledger_unlink(self) -> bool {
            matches!(self, Self::UnlinkLedgerCommit | Self::UnlinkLedgerAbort)
        }
        fn ledger_stage(self) -> bool {
            self.ledger_unlink() || matches!(self, Self::SyncLedgerCommit | Self::SyncLedgerAbort)
        }
        fn committed(self) -> bool {
            matches!(
                self,
                Self::FinalizeCommit
                    | Self::RetireCommit
                    | Self::UnlinkLedgerCommit
                    | Self::SyncLedgerCommit
            )
        }
    }
    #[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
    #[serde(rename_all = "kebab-case")]
    enum Hold {
        BeforeCommit,
        AfterCommit,
        BeforeUnlink,
        AfterUnlink,
        AfterDirectorySync,
    }
    #[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct LedgerImage {
        dev: u64,
        inode: u64,
        length: u64,
        sha256: String,
    }
    #[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
    struct ChartRow(String, String, i64, String, i64, String);
    #[derive(Debug, Deserialize, Serialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Request {
        version: u32,
        directory_fd: i32,
        lock_fd: i32,
        action: Action,
        pending_marker: String,
        terminal_marker: String,
        before_rows: Vec<ChartRow>,
        after_rows: Vec<ChartRow>,
        expected_edit_raw: String,
        hold: Option<Hold>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archive_sha256: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ledger_image: Option<LedgerImage>,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Response {
        version: u32,
        request_sha256: String,
        action: Action,
        post_rows_sha256: String,
        receipt_sha256: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        archive_sha256: Option<String>,
        sqlite_version: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        retired_ledger: Option<LedgerImage>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ledger_absent: Option<bool>,
    }
    fn canonical<T: Serialize>(v: &T) -> Result<Vec<u8>> {
        let v = serde_json::to_value(v).map_err(|_| "Invalid request value")?;
        serde_json::to_vec(&v).map_err(|_| "Invalid request encoding")
    }
    fn lower_hex(v: &str, n: usize) -> bool {
        v.len() == n
            && v.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    }
    fn validate(r: &Request) -> Result<(MarkerBody, String)> {
        if r.version != 1
            || r.directory_fd < 3
            || r.lock_fd < 3
            || r.directory_fd == r.lock_fd
            || r.before_rows.len() != 2
            || r.after_rows.len() != 2
            || r.expected_edit_raw.is_empty()
            || r.expected_edit_raw.len() > MAX_EDIT
        {
            return Err("Invalid bounded recovery transaction request");
        }
        let pending = MarkerBody::decode(r.pending_marker.as_bytes())?;
        let terminal = MarkerBody::decode(r.terminal_marker.as_bytes())?;
        if r.action.retirement() != r.archive_sha256.as_ref().is_some_and(|v| lower_hex(v, 64))
            || (!r.action.retirement() && r.archive_sha256.is_some())
        {
            return Err("Exact terminal archive digest required only for retirement");
        }
        if r.action.ledger_unlink()
            != r.ledger_image.as_ref().is_some_and(|v| {
                v.inode != 0 && v.length > 0 && v.length <= 1024 * 1024 && lower_hex(&v.sha256, 64)
            })
            || (!r.action.ledger_unlink() && r.ledger_image.is_some())
        {
            return Err("Exact bounded ledger inode image required only for ledger unlink");
        }
        if r.hold.is_some_and(|h| {
            if r.action.ledger_unlink() {
                !matches!(
                    h,
                    Hold::BeforeUnlink | Hold::AfterUnlink | Hold::AfterDirectorySync
                )
            } else if r.action.ledger_stage() {
                h != Hold::AfterDirectorySync
            } else {
                !matches!(h, Hold::BeforeCommit | Hold::AfterCommit)
            }
        }) {
            return Err("Unsupported operation-specific fault hold");
        }
        let phase = if r.action.committed() {
            MarkerPhase::Committed
        } else {
            MarkerPhase::Aborted
        };
        let mut expected = pending.clone();
        expected.phase = phase;
        if pending.phase != MarkerPhase::Pending || terminal != expected {
            return Err("Exact terminal receipt identity differs");
        }
        let mut dirty = None;
        for (before, after) in r.before_rows.iter().zip(&r.after_rows) {
            if before.0.is_empty()
                || before.0.len() > 256
                || before.1 != pending.workspace
                || before.2 < 1
                || before.4 < 1
                || before.2 < before.4
                || before.3.is_empty()
                || before.5.is_empty()
                || before.0 != after.0
                || before.1 != after.1
                || before.2 != after.2
                || before.3 != after.3
                || after.4 != before.2
                || after.5 != before.3
            {
                return Err("Not a complete exact saved-only row transition");
            }
            if before.2 != before.4 {
                if before.4.checked_add(1) != Some(before.2) || dirty.is_some() {
                    return Err("Expected exactly one prior dirty revision");
                }
                dirty = Some(before);
            }
        }
        if r.before_rows[0].0 >= r.before_rows[1].0 {
            return Err("Wrong sorted unique workspace inventory");
        }
        let dirty = dirty.ok_or("Missing dirty prior row")?;
        // Original Python validates the opaque Chart domain and its hashes;
        // Rust checks exact raw receipt plus generic historical identity.
        let edit: Value = serde_json::from_str(&r.expected_edit_raw)
            .map_err(|_| "Invalid prior edit identity")?;
        let op = edit
            .get("operation")
            .and_then(Value::as_str)
            .ok_or("Missing edit operation")?;
        if !lower_hex(op, 32)
            || edit.get("workspace").and_then(Value::as_str) != Some(pending.workspace.as_str())
            || edit.get("snapshot").and_then(Value::as_str) != Some(pending.snapshot.as_str())
            || edit.get("boot").and_then(Value::as_str) != Some(pending.boot.as_str())
            || edit.get("pid").and_then(Value::as_u64) != Some(pending.pid)
            || edit.get("workerDigest").and_then(Value::as_str) != Some(pending.digest.as_str())
            || edit.get("owner").and_then(Value::as_str) != Some(pending.owner.as_str())
            || edit.get("module").and_then(Value::as_str) != Some(pending.module.as_str())
            || edit.get("chart").and_then(Value::as_str) != Some(dirty.0.as_str())
            || edit.get("baseRevision").and_then(Value::as_i64) != Some(dirty.4)
            || edit.get("revision").and_then(Value::as_i64) != Some(dirty.2)
            || edit.get("sequence").and_then(Value::as_u64) != Some(1)
            || edit.get("epoch").and_then(Value::as_u64) != Some(1)
        {
            return Err("Prior edit historical identity differs");
        }
        Ok((pending, op.to_owned()))
    }
    fn parse(raw: &[u8]) -> Result<Request> {
        if raw.is_empty() || raw.len() > MAX_REQUEST {
            return Err("Recovery DB request size");
        }
        let r: Request = serde_json::from_slice(raw).map_err(|_| "Recovery DB request schema")?;
        if canonical(&r)? != raw {
            return Err("Noncanonical recovery DB request");
        }
        Ok(r)
    }
    fn table_type(conn: &Connection, name: &str) -> Result<Option<String>> {
        let mut stmt = conn
            .prepare("SELECT type FROM sqlite_schema WHERE name=?1")
            .map_err(|_| "SQLite schema read")?;
        let mut rows = stmt
            .query(params![name])
            .map_err(|_| "SQLite schema read")?;
        let first = rows
            .next()
            .map_err(|_| "SQLite schema read")?
            .map(|r| r.get::<_, String>(0))
            .transpose()
            .map_err(|_| "SQLite schema type")?;
        if rows.next().map_err(|_| "SQLite schema read")?.is_some() {
            return Err("Ambiguous SQLite schema");
        }
        Ok(first)
    }
    fn columns(conn: &Connection, table: &str, expected: &[(&str, &str, i64, i64)]) -> Result<()> {
        if table_type(conn, table)?.as_deref() != Some("table") {
            return Err("Expected original SQLite table");
        }
        let pragma = match table {
            "charts" => "PRAGMA table_xinfo(charts)",
            "native_save_fence" => "PRAGMA table_xinfo(native_save_fence)",
            "native_editor_fixture_receipts" => {
                "PRAGMA table_xinfo(native_editor_fixture_receipts)"
            }
            "native_save_transaction_receipt" => {
                "PRAGMA table_xinfo(native_save_transaction_receipt)"
            }
            _ => return Err("Unsupported original schema"),
        };
        let mut stmt = conn
            .prepare(pragma)
            .map_err(|_| "SQLite column inspection")?;
        let mut rows = stmt.query([]).map_err(|_| "SQLite column inspection")?;
        for (name, kind, notnull, pk) in expected {
            let row = rows
                .next()
                .map_err(|_| "SQLite column inspection")?
                .ok_or("Missing column")?;
            let got_name: String = row.get(1).map_err(|_| "Column name")?;
            let got_kind: String = row.get(2).map_err(|_| "Column type")?;
            let got_notnull: i64 = row.get(3).map_err(|_| "Column nullability")?;
            let default: Option<String> = row.get(4).map_err(|_| "Column default")?;
            let got_pk: i64 = row.get(5).map_err(|_| "Column primary key")?;
            let hidden: i64 = row.get(6).map_err(|_| "Hidden column")?;
            if got_name != *name
                || got_kind != *kind
                || got_notnull != *notnull
                || got_pk != *pk
                || default.is_some()
                || hidden != 0
            {
                return Err("Original table schema differs");
            }
        }
        if rows
            .next()
            .map_err(|_| "SQLite column inspection")?
            .is_some()
        {
            return Err("Unexpected original column");
        }
        let triggers: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='trigger' AND tbl_name=?1",
                params![table],
                |r| r.get(0),
            )
            .map_err(|_| "Trigger check")?;
        if triggers != 0 {
            return Err("Unexpected original table trigger");
        }
        let fk = match table {
            "charts" => "PRAGMA foreign_key_list(charts)",
            "native_save_fence" => "PRAGMA foreign_key_list(native_save_fence)",
            "native_editor_fixture_receipts" => {
                "PRAGMA foreign_key_list(native_editor_fixture_receipts)"
            }
            "native_save_transaction_receipt" => {
                "PRAGMA foreign_key_list(native_save_transaction_receipt)"
            }
            _ => return Err("Unsupported original schema"),
        };
        let mut fks = conn.prepare(fk).map_err(|_| "Foreign key check")?;
        if fks
            .query([])
            .map_err(|_| "Foreign key check")?
            .next()
            .map_err(|_| "Foreign key check")?
            .is_some()
        {
            return Err("Unexpected original table foreign key");
        }
        Ok(())
    }
    const CHARTS: &[(&str, &str, i64, i64)] = &[
        ("id", "TEXT", 0, 1),
        ("workspace", "TEXT", 1, 0),
        ("revision", "INTEGER", 1, 0),
        ("document", "TEXT", 1, 0),
        ("saved_revision", "INTEGER", 0, 0),
        ("saved_document", "TEXT", 0, 0),
    ];
    const EDIT: &[(&str, &str, i64, i64)] = &[
        ("operation", "TEXT", 0, 1),
        ("workspace", "TEXT", 1, 0),
        ("receipt", "TEXT", 1, 0),
    ];
    const RECEIPT: &[(&str, &str, i64, i64)] =
        &[("singleton", "INTEGER", 0, 1), ("marker", "BLOB", 1, 0)];
    fn rows(conn: &Connection, workspace: &str) -> Result<Vec<ChartRow>> {
        let mut stmt=conn.prepare("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=?1 ORDER BY id LIMIT 3").map_err(|_|"Original row read")?;
        let found = stmt
            .query_map(params![workspace], |row| {
                Ok(ChartRow(
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .map_err(|_| "Original row read")?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| "Original row type mismatch")?;
        Ok(found)
    }
    fn check_edit(
        conn: &Connection,
        workspace: &str,
        operation: &str,
        expected: &str,
    ) -> Result<()> {
        let mut stmt=conn.prepare("SELECT operation,workspace,receipt FROM native_editor_fixture_receipts WHERE workspace=?1 LIMIT 2").map_err(|_|"Original edit receipt read")?;
        let found = stmt
            .query_map(params![workspace], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|_| "Original edit receipt read")?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| "Original edit receipt type")?;
        if found.as_slice()
            != [(
                operation.to_owned(),
                workspace.to_owned(),
                expected.to_owned(),
            )]
        {
            return Err("Exact prior raw edit receipt differs");
        }
        Ok(())
    }
    fn receipt(conn: &Connection) -> Result<Option<Vec<u8>>> {
        if table_type(conn, "native_save_transaction_receipt")?.is_none() {
            return Ok(None);
        }
        columns(conn, "native_save_transaction_receipt", RECEIPT)?;
        let mut stmt = conn
            .prepare("SELECT singleton,marker FROM native_save_transaction_receipt LIMIT 2")
            .map_err(|_| "Receipt read")?;
        let mut found = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))
            .map_err(|_| "Receipt read")?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| "Receipt type")?;
        if found.len() != 1 || found[0].0 != 1 {
            return Err("Exact single same-DB receipt required");
        }
        let raw = found.pop().unwrap().1;
        MarkerBody::decode(&raw)?;
        Ok(Some(raw))
    }
    fn compensate(conn: &Connection, from: &[ChartRow], to: &[ChartRow]) -> Result<()> {
        for (old, new) in from.iter().zip(to) {
            let changed=conn.execute("UPDATE charts SET saved_revision=?1,saved_document=?2 WHERE id=?3 AND workspace=?4 AND revision=?5 AND document=?6 AND saved_revision=?7 AND saved_document=?8",params![new.4,new.5,old.0,old.1,old.2,old.3,old.4,old.5]).map_err(|_|"Saved-only SQLite CAS rejected")?;
            if changed != 1 {
                return Err("Saved-only SQLite CAS mismatch");
            }
        }
        Ok(())
    }
    fn check_path(path: &Path, required: bool) -> Result<Option<(u64, u64)>> {
        match fs::symlink_metadata(path) {
            Ok(info) => {
                if !info.is_file()
                    || info.uid() != unsafe { libc::geteuid() }
                    || info.nlink() != 1
                    || (required && info.len() == 0)
                {
                    return Err("Unowned, linked or invalid SQLite file");
                }
                Ok(Some((info.dev(), info.ino())))
            }
            Err(e) if !required && e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err("Required original SQLite file missing"),
        }
    }
    // Read only fixed, owned, non-linked files in the exact disposable
    // platform directory. The cooperative inherited flock remains held;
    // this is not protection against arbitrary same-UID process interference.
    fn owned_dir(path: &Path) -> Result<()> {
        let st =
            fs::symlink_metadata(path).map_err(|_| "Terminal archive directory unavailable")?;
        if !st.is_dir() || st.uid() != unsafe { libc::geteuid() } {
            return Err("Terminal archive directory identity differs");
        }
        Ok(())
    }
    fn read_owned(path: &Path, max: u64) -> Result<Vec<u8>> {
        let expected = check_path(path, true)?;
        let mut f = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            .map_err(|_| "Cannot read exact terminal archive evidence")?;
        let st = f.metadata().map_err(|_| "Terminal evidence metadata")?;
        if !st.is_file()
            || st.uid() != unsafe { libc::geteuid() }
            || st.nlink() != 1
            || Some((st.dev(), st.ino())) != expected
            || st.len() == 0
            || st.len() > max
        {
            return Err("Terminal archive evidence identity or size differs");
        }
        let mut raw = Vec::new();
        (&mut f)
            .take(max + 1)
            .read_to_end(&mut raw)
            .map_err(|_| "Read bounded terminal evidence")?;
        if raw.len() as u64 != st.len() || check_path(path, true)? != expected {
            return Err("Terminal archive evidence changed while reading");
        }
        Ok(raw)
    }
    fn exact_envelope(raw: &[u8]) -> Result<Value> {
        let v: Value = serde_json::from_slice(raw).map_err(|_| "Invalid terminal JSON envelope")?;
        let body = v.get("body").ok_or("Missing terminal envelope body")?;
        if v.as_object().map(|x| x.len()) != Some(2)
            || canonical(&v)? != raw
            || v.get("checksum").and_then(Value::as_str) != Some(sha256(&canonical(body)?).as_str())
        {
            return Err("Terminal envelope checksum or canonical encoding differs");
        }
        Ok(body.clone())
    }
    fn exact_archive(
        r: &Request,
        marker: &MarkerBody,
        root: &Path,
        post: &[ChartRow],
    ) -> Result<()> {
        if !r.action.retirement() {
            return Ok(());
        }
        let platform = root.join("platform");
        let snapshots = platform.join("snapshots");
        owned_dir(&platform)?;
        owned_dir(&snapshots)?;
        const MAX_ARCHIVE: u64 = 128 * 1024 * 1024;
        let archive = read_owned(&platform.join("release-fixture-history.json"), MAX_ARCHIVE)?;
        if Some(sha256(&archive).as_str()) != r.archive_sha256.as_deref() {
            return Err("Exact durable release archive SHA256 differs");
        }
        let archived = exact_envelope(&archive)?;
        let phase = if r.action.committed() {
            "committed"
        } else {
            "aborted"
        };
        let decision = serde_json::json!({"transaction": marker.transaction, "intentHash": marker.intent_hash,
            "decision": if r.action.committed() { "commit" } else { "abort" }});
        let edit: Value =
            serde_json::from_str(&r.expected_edit_raw).map_err(|_| "Invalid exact prior edit")?;
        if archived.as_object().map(|v| v.len()) != Some(10)
            || archived.get("version").and_then(Value::as_u64) != Some(1)
            || archived.get("transaction").and_then(Value::as_str)
                != Some(marker.transaction.as_str())
            || archived.get("intentHash").and_then(Value::as_str)
                != Some(marker.intent_hash.as_str())
            || archived.get("terminal").and_then(Value::as_str) != Some(phase)
            || archived.get("decision") != Some(&decision)
            || archived.get("receipt").and_then(Value::as_str)
                != Some(STANDARD.encode(r.terminal_marker.as_bytes()).as_str())
            || archived.get("rowsHash").and_then(Value::as_str)
                != Some(sha256(&canonical(&post)?).as_str())
            || archived.get("editHash").and_then(Value::as_str)
                != Some(sha256(&canonical(&edit)?).as_str())
        {
            return Err("Terminal archive identity or exact row/edit proof differs");
        }
        let journal = read_owned(
            &platform.join("native-dirty-save-fixture.json"),
            MAX_ARCHIVE,
        )?;
        if archived.get("journal").and_then(Value::as_str)
            != Some(STANDARD.encode(&journal).as_str())
        {
            return Err("Exact archived journal differs");
        }
        let journal_body = exact_envelope(&journal)?;
        let intent = journal_body
            .get("intent")
            .ok_or("Missing exact journal intent")?;
        if journal_body.as_object().map(|v| v.len()) != Some(2)
            || journal_body.get("phase").and_then(Value::as_str) != Some(phase)
            || sha256(&canonical(intent)?) != marker.intent_hash
            || intent.get("beforeRows")
                != Some(&serde_json::to_value(&r.before_rows).map_err(|_| "Invalid before rows")?)
            || intent.get("afterRows")
                != Some(&serde_json::to_value(&r.after_rows).map_err(|_| "Invalid after rows")?)
            || intent.get("edit") != Some(&edit)
        {
            return Err("Exact durable journal intent differs");
        }
        let snap = read_owned(
            &snapshots.join(format!("{}.json", marker.snapshot)),
            MAX_ARCHIVE,
        )?;
        let snapshot_key = if r.action.committed() {
            "afterSnapshot"
        } else {
            "beforeSnapshot"
        };
        if archived.get("snapshotHash").and_then(Value::as_str) != Some(sha256(&snap).as_str())
            || intent.get(snapshot_key).and_then(Value::as_str)
                != Some(STANDARD.encode(&snap).as_str())
            || read_owned(
                &platform.join("native-dirty-save-decision.json"),
                MAX_ARCHIVE,
            )? != canonical(&decision)?
            || read_owned(&platform.join("native-save-fence.json"), MAX_ARCHIVE)?
                != r.terminal_marker.as_bytes()
        {
            return Err("Exact terminal snapshot, decision or Host fence differs");
        }
        Ok(())
    }
    fn hold(request: Option<Hold>, phase: Hold) -> Result<()> {
        if request == Some(phase) {
            println!(
                "FIXTURE_RUST_DB_HOLD {}",
                match phase {
                    Hold::BeforeCommit => "before-commit",
                    Hold::AfterCommit => "after-commit",
                    Hold::BeforeUnlink => "before-unlink",
                    Hold::AfterUnlink => "after-unlink",
                    Hold::AfterDirectorySync => "after-directory-sync",
                }
            );
            io::stdout()
                .flush()
                .map_err(|_| "Cannot emit DB fault boundary")?;
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        Ok(())
    }
    const LEDGER: &str = "native-save-fence.sqlite3";
    const LEDGER_MAX: u64 = 1024 * 1024;
    fn absent_ledger_sidecars(directory: &Path) -> Result<()> {
        for name in [
            "native-save-fence.sqlite3-wal",
            "native-save-fence.sqlite3-shm",
            "native-save-fence.sqlite3-journal",
        ] {
            match fs::symlink_metadata(directory.join(name)) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => return Err("Original ledger sidecar exists or is unverified"),
            }
        }
        Ok(())
    }
    fn ledger_inode(path: &Path, expected: &LedgerImage) -> Result<fs::File> {
        let mut f = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            .map_err(|_| "Exact original ledger inode unavailable")?;
        let st = f
            .metadata()
            .map_err(|_| "Original ledger metadata unavailable")?;
        let identity = Some((expected.dev, expected.inode));
        if !st.is_file()
            || st.uid() != unsafe { libc::geteuid() }
            || st.nlink() != 1
            || Some((st.dev(), st.ino())) != identity
            || st.len() != expected.length
            || expected.length > LEDGER_MAX
            || check_path(path, true)? != identity
        {
            return Err("Exact original ledger inode or size differs");
        }
        let mut bytes = Vec::new();
        (&mut f)
            .take(LEDGER_MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Cannot read exact ledger image")?;
        if bytes.len() as u64 != expected.length
            || sha256(&bytes) != expected.sha256
            || check_path(path, true)? != identity
        {
            return Err("Exact original ledger image differs");
        }
        Ok(f)
    }
    fn verify_ledger_marker(path: &Path, expected: &str) -> Result<()> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|_| "Read exact original ledger")?;
        conn.busy_timeout(Duration::from_millis(250))
            .map_err(|_| "Ledger busy timeout")?;
        conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; BEGIN;")
            .map_err(|_| "Read-only ledger transaction")?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .map_err(|_| "Ledger journal mode")?;
        let count: i64 = conn
            .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
            .map_err(|_| "Ledger schema count")?;
        if mode != "delete" || count != 1 {
            return Err("Unexpected original standalone ledger schema or journal mode");
        }
        columns(&conn, "native_save_fence", RECEIPT)?;
        let mut stmt = conn
            .prepare("SELECT singleton,marker FROM native_save_fence LIMIT 2")
            .map_err(|_| "Ledger marker read")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))
            .map_err(|_| "Ledger marker read")?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| "Ledger marker type")?;
        if rows.as_slice() != [(1, expected.as_bytes().to_vec())] {
            return Err("Exact single-scope terminal ledger marker differs");
        }
        MarkerBody::decode(&rows[0].1)?;
        drop(stmt);
        conn.execute_batch("COMMIT")
            .map_err(|_| "Ledger read transaction end")?;
        Ok(())
    }
    fn ledger_absent(directory: &Path) -> Result<()> {
        match fs::symlink_metadata(directory.join(LEDGER)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => absent_ledger_sidecars(directory),
            _ => Err("Exact original ledger absence unverified"),
        }
    }
    fn unlink_ledger(
        r: &Request,
        marker: &MarkerBody,
        operation: &str,
        dir: &fs::File,
        root: &Path,
        path: &Path,
        identity: Option<(u64, u64)>,
    ) -> Result<Vec<ChartRow>> {
        let directory = root.join("modules/chart");
        let post = if r.action.committed() {
            &r.after_rows
        } else {
            &r.before_rows
        };
        let expected = r.ledger_image.as_ref();
        let ledger = directory.join(LEDGER);
        // Retain exact validated fd until exit. The original cooperative
        // profile lock excludes ordinary writers across all steps.
        let _inode = if let Some(expected) = expected {
            absent_ledger_sidecars(&directory)?;
            let inode = ledger_inode(&ledger, expected)?;
            verify_ledger_marker(&ledger, &r.terminal_marker)?;
            absent_ledger_sidecars(&directory)?;
            Some(inode)
        } else {
            ledger_absent(&directory)?;
            None
        };
        let mut db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|_| "Read exact original Chart DB for ledger retirement")?;
        if check_path(path, true)? != identity {
            return Err("Original Chart DB inode changed");
        }
        db.busy_timeout(Duration::from_millis(250))
            .map_err(|_| "Read-only DB busy timeout")?;
        db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")
            .map_err(|_| "Set read-only ledger preflight")?;
        let mode: String = db
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(|_| "Read original journal mode")?;
        if mode != "wal" {
            return Err("Expected original Chart WAL");
        }
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|_| "Read-only exact Chart transaction")?;
        columns(&tx, "charts", CHARTS)?;
        columns(&tx, "native_editor_fixture_receipts", EDIT)?;
        if rows(&tx, &marker.workspace)? != *post || receipt(&tx)?.is_some() {
            return Err(
                "Exact terminal rows and absent same-DB receipt required before ledger unlink",
            );
        }
        check_edit(&tx, &marker.workspace, operation, &r.expected_edit_raw)?;
        exact_archive(r, marker, root, post)?;
        // Re-read exact bytes, inode and namespace after all reads and before
        // the one fixed unlink under the still-held original profile lock.
        if let Some(expected) = expected {
            absent_ledger_sidecars(&directory)?;
            let _recheck = ledger_inode(&ledger, expected)?;
            hold(r.hold, Hold::BeforeUnlink)?;
            let name = CString::new(LEDGER).map_err(|_| "Fixed ledger name")?;
            if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) } != 0 {
                return Err("Exact original ledger unlink refused");
            }
            hold(r.hold, Hold::AfterUnlink)?;
        } else {
            // Original observed absent prefix may follow a kill before
            // directory fsync. Never rewrite or repeat unlink; make the
            // exact already-absent namespace durable before Host removal.
            ledger_absent(&directory)?;
        }
        dir.sync_all()
            .map_err(|_| "Original Chart directory fsync refused")?;
        hold(r.hold, Hold::AfterDirectorySync)?;
        ledger_absent(&directory)?;
        if rows(&tx, &marker.workspace)? != *post
            || receipt(&tx)?.is_some()
            || check_path(path, true)? != identity
        {
            return Err("Ledger unlink changed original terminal Chart evidence");
        }
        check_edit(&tx, &marker.workspace, operation, &r.expected_edit_raw)?;
        exact_archive(r, marker, root, post)?;
        tx.commit().map_err(|_| "Read-only Chart transaction end")?;
        if rows(&db, &marker.workspace)? != *post || receipt(&db)?.is_some() {
            return Err("Ledger unlink post-readback differs");
        }
        check_edit(&db, &marker.workspace, operation, &r.expected_edit_raw)?;
        ledger_absent(&directory)?;
        exact_archive(r, marker, root, post)?;
        Ok(post.clone())
    }
    fn execute(r: &Request) -> Result<Vec<ChartRow>> {
        let (marker, operation) = validate(r)?;
        let (dir, data_root) = owned_directory(r.directory_fd, DisposableDirectory::ChartDatabase)?;
        let _lock = inherited_lock(r.lock_fd, &data_root)?;
        let directory = data_root.join("modules/chart");
        let dinfo = dir.metadata().map_err(|_| "Original DB directory fd")?;
        let actual = fs::symlink_metadata(&directory).map_err(|_| "Original DB directory path")?;
        if !actual.is_dir() || actual.dev() != dinfo.dev() || actual.ino() != dinfo.ino() {
            return Err("Original DB directory identity changed");
        }
        let path = directory.join("chart.db");
        let identity = check_path(&path, true)?;
        for sidecar in ["chart.db-wal", "chart.db-shm", "chart.db-journal"] {
            check_path(&directory.join(sidecar), false)?;
        }
        if r.action.ledger_stage() {
            return unlink_ledger(r, &marker, &operation, &dir, &data_root, &path, identity);
        }
        let mut conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| "Cannot open exact original Chart DB")?;
        if check_path(&path, true)? != identity {
            return Err("Original Chart DB inode changed");
        }
        conn.busy_timeout(Duration::from_millis(250))
            .map_err(|_| "Set SQLite busy timeout")?;
        conn.execute_batch("PRAGMA synchronous=FULL; PRAGMA trusted_schema=OFF;")
            .map_err(|_| "Set exact SQLite recovery pragmas")?;
        let journal: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(|_| "Read journal mode")?;
        let synchronous: i64 = conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))
            .map_err(|_| "Read synchronous mode")?;
        if journal != "wal" || synchronous != 2 {
            return Err("Expected original WAL and synchronous FULL");
        }
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| "BEGIN IMMEDIATE refused")?;
        columns(&tx, "charts", CHARTS)?;
        columns(&tx, "native_editor_fixture_receipts", EDIT)?;
        let expected = if matches!(r.action, Action::AbortUnapplied | Action::RetireAbort) {
            &r.before_rows
        } else {
            &r.after_rows
        };
        let post = if r.action.committed() {
            &r.after_rows
        } else {
            &r.before_rows
        };
        if rows(&tx, &marker.workspace)? != *expected {
            return Err("Exact raw current/saved rows changed");
        }
        check_edit(&tx, &marker.workspace, &operation, &r.expected_edit_raw)?;
        let prior = receipt(&tx)?;
        exact_archive(r, &marker, &data_root, post)?;
        if r.action.retirement() {
            if prior.as_deref() != Some(r.terminal_marker.as_bytes()) {
                return Err("Exact terminal same-DB receipt differs");
            }
            // DROP must never implicitly cascade into unrelated tables,
            // even if this copied fixture schema was modified.
            let incoming: i64 = tx.query_row(
                "SELECT count(*) FROM sqlite_schema s, pragma_foreign_key_list(s.name) f WHERE s.type='table' AND f.\"table\"='native_save_transaction_receipt' COLLATE NOCASE",
                [], |row| row.get(0))
                .map_err(|_| "Retirement incoming foreign key inspection refused")?;
            if incoming != 0 {
                return Err("Unexpected incoming receipt foreign key");
            }
            tx.execute_batch("DROP TABLE native_save_transaction_receipt")
                .map_err(|_| "Exact terminal receipt retirement refused")?;
        } else if r.action == Action::AbortUnapplied {
            if prior.is_some() {
                return Err("No-effect abort requires absent receipt");
            }
            tx.execute("CREATE TABLE native_save_transaction_receipt(singleton INTEGER PRIMARY KEY CHECK(singleton=1), marker BLOB NOT NULL)",[]).map_err(|_|"Create exact same-DB receipt refused")?;
            if tx
                .execute(
                    "INSERT INTO native_save_transaction_receipt VALUES(1,?1)",
                    params![r.terminal_marker.as_bytes()],
                )
                .map_err(|_| "Insert exact receipt refused")?
                != 1
            {
                return Err("Insert exact receipt mismatch");
            }
        } else {
            if prior.as_deref() != Some(r.pending_marker.as_bytes()) {
                return Err("Exact pending receipt differs");
            }
            if r.action == Action::CompensateOld {
                compensate(&tx, &r.after_rows, &r.before_rows)?;
            }
            if tx.execute("UPDATE native_save_transaction_receipt SET marker=?1 WHERE singleton=1 AND marker=?2",params![r.terminal_marker.as_bytes(),r.pending_marker.as_bytes()]).map_err(|_|"Terminal receipt CAS refused")?!=1{return Err("Terminal receipt CAS mismatch");}
        }
        let expected_receipt = (!r.action.retirement()).then_some(r.terminal_marker.as_bytes());
        if rows(&tx, &marker.workspace)? != *post || receipt(&tx)?.as_deref() != expected_receipt {
            return Err("Exact same-DB precommit result differs");
        }
        check_edit(&tx, &marker.workspace, &operation, &r.expected_edit_raw)?;
        exact_archive(r, &marker, &data_root, post)?;
        hold(r.hold, Hold::BeforeCommit)?;
        tx.commit().map_err(|_| "SQLite COMMIT unacknowledged")?;
        hold(r.hold, Hold::AfterCommit)?;
        let observed = rows(&conn, &marker.workspace)?;
        if observed != *post
            || receipt(&conn)?.as_deref() != expected_receipt
            || check_path(&path, true)? != identity
        {
            return Err("SQLite COMMIT result unverified");
        }
        check_edit(&conn, &marker.workspace, &operation, &r.expected_edit_raw)?;
        exact_archive(r, &marker, &data_root, post)?;
        Ok(observed)
    }
    pub fn run() -> Result<()> {
        if std::env::args_os().len() != 1 {
            return Err("No SQL or path arguments accepted");
        }
        let mut raw = Vec::new();
        io::stdin()
            .take((MAX_REQUEST + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| "Read bounded input")?;
        let request = parse(&raw)?;
        let result = execute(&request)?;
        let response = Response {
            version: 1,
            request_sha256: sha256(&raw),
            action: request.action,
            post_rows_sha256: sha256(&canonical(&result)?),
            receipt_sha256: (!request.action.retirement())
                .then(|| sha256(request.terminal_marker.as_bytes())),
            archive_sha256: request.archive_sha256.clone(),
            sqlite_version: rusqlite::version().to_owned(),
            retired_ledger: request.ledger_image.clone(),
            ledger_absent: request.action.ledger_stage().then_some(true),
        };
        let output = serde_json::to_vec(&response).map_err(|_| "Encode exact response")?;
        io::stdout()
            .lock()
            .write_all(&output)
            .map_err(|_| "Write exact response")?;
        Ok(())
    }
}
#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match linux::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Rust fixture recovery DB refused: {error}");
            std::process::ExitCode::from(2)
        }
    }
}
#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("Rust fixture recovery DB requires Linux scoped lock/directory fd");
    std::process::ExitCode::from(2)
}
