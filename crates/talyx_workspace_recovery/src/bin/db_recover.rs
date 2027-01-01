//! Bounded stopped-profile same-DB recovery transaction. No caller SQL,
//! current-document mutation, live Chart business logic or generic paths.
#[cfg(target_os = "linux")]
mod linux {
    use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
    use serde::{Deserialize, Serialize};
    use serde_json::Value;
    use std::{
        fs,
        io::{self, Read, Write},
        os::unix::fs::MetadataExt,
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
    }
    #[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
    #[serde(rename_all = "kebab-case")]
    enum Hold {
        BeforeCommit,
        AfterCommit,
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
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Response {
        version: u32,
        request_sha256: String,
        action: Action,
        post_rows_sha256: String,
        receipt_sha256: String,
        sqlite_version: String,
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
        let phase = if r.action == Action::FinalizeCommit {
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
    fn hold(request: Option<Hold>, phase: Hold) -> Result<()> {
        if request == Some(phase) {
            println!(
                "FIXTURE_RUST_DB_HOLD {}",
                if phase == Hold::BeforeCommit {
                    "before-commit"
                } else {
                    "after-commit"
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
        let expected = if r.action == Action::AbortUnapplied {
            &r.before_rows
        } else {
            &r.after_rows
        };
        let post = if r.action == Action::FinalizeCommit {
            &r.after_rows
        } else {
            &r.before_rows
        };
        if rows(&tx, &marker.workspace)? != *expected {
            return Err("Exact raw current/saved rows changed");
        }
        check_edit(&tx, &marker.workspace, &operation, &r.expected_edit_raw)?;
        let prior = receipt(&tx)?;
        if r.action == Action::AbortUnapplied {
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
        if rows(&tx, &marker.workspace)? != *post
            || receipt(&tx)?.as_deref() != Some(r.terminal_marker.as_bytes())
        {
            return Err("Exact same-DB precommit result differs");
        }
        check_edit(&tx, &marker.workspace, &operation, &r.expected_edit_raw)?;
        hold(r.hold, Hold::BeforeCommit)?;
        tx.commit().map_err(|_| "SQLite COMMIT unacknowledged")?;
        hold(r.hold, Hold::AfterCommit)?;
        let observed = rows(&conn, &marker.workspace)?;
        if observed != *post
            || receipt(&conn)?.as_deref() != Some(r.terminal_marker.as_bytes())
            || check_path(&path, true)? != identity
        {
            return Err("SQLite COMMIT result unverified");
        }
        check_edit(&conn, &marker.workspace, &operation, &r.expected_edit_raw)?;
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
            receipt_sha256: sha256(request.terminal_marker.as_bytes()),
            sqlite_version: rusqlite::version().to_owned(),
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
