//! Original Host records only. Authentication, tokens, callbacks and the exact
//! Python caller object remain with the Host. No arbitrary SQL or filenames.
#![cfg(target_os = "linux")]
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs::{self, File},
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Component, PathBuf},
    sync::Mutex,
    time::Duration,
};
use talyx_workspace_recovery::linux_scope::inherited_lock;
const LIMIT: usize = 32 * 1024 * 1024;
const COUNT: usize = 65536;
type R<T> = Result<T, i32>;
fn strv(v: &Value) -> R<&str> {
    v.as_str().ok_or(libc::EINVAL)
}
fn num(v: &Value) -> R<f64> {
    v.as_f64().filter(|v| v.is_finite()).ok_or(libc::EINVAL)
}
fn obj(v: &Value) -> R<&Map<String, Value>> {
    v.as_object().ok_or(libc::EINVAL)
}
fn mutobj(v: &mut Value) -> R<&mut Map<String, Value>> {
    v.as_object_mut().ok_or(libc::EINVAL)
}
fn db_err(_: rusqlite::Error) -> i32 {
    libc::EIO
}
fn dup(fd: RawFd) -> R<File> {
    let n = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    if n < 0 {
        Err(libc::EBADF)
    } else {
        Ok(unsafe { File::from_raw_fd(n) })
    }
}
#[derive(Default)]
struct Lifecycle {
    tasks: Map<String, Value>,
    ended: Map<String, Value>,
    runs: Map<String, Value>,
    open: HashMap<String, u64>,
    dispatch: u64,
    terminals: u64,
}
impl Lifecycle {
    fn call(&mut self, r: &Value) -> R<Value> {
        let op = strv(&r["op"])?;
        match op {
            "task_start" => {
                let row = &r["row"];
                let id = strv(&row["taskId"])?;
                obj(row)?;
                let cutoff = num(&r["cutoff"])?;
                // Original ordered ended dictionary: stop at the first not-yet-expired entry.
                let ids: Vec<_> = self
                    .ended
                    .iter()
                    .take_while(|(_, v)| v.as_f64().is_some_and(|x| x <= cutoff))
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in ids {
                    self.ended.shift_remove(&k);
                    self.tasks.shift_remove(&k);
                }
                if self.tasks.len() >= COUNT {
                    return Err(libc::ENOSPC);
                }
                if self.tasks.contains_key(id) {
                    return Err(libc::EEXIST);
                }
                self.tasks.insert(id.to_owned(), row.clone());
                Ok(json!(id))
            }
            "task_get" => Ok(self
                .tasks
                .get(strv(&r["id"])?)
                .cloned()
                .unwrap_or(Value::Null)),
            "task_progress" | "task_end" => {
                let id = strv(&r["id"])?;
                let Some(row) = self.tasks.get_mut(id) else {
                    return Ok(Value::Null);
                };
                if row["module"] != r["module"] {
                    return Ok(Value::Null);
                }
                if op == "task_progress" {
                    mutobj(row)?.insert("progress".into(), r["value"].clone());
                } else {
                    let now = num(&r["now"])?;
                    if r["error"].is_null() {
                        row["state"] = json!("completed");
                        row["result"] = r["result"].clone();
                    } else {
                        row["state"] = json!(if r["error"]["code"] == "cancelled" {
                            "cancelled"
                        } else {
                            "failed"
                        });
                        row["error"] = r["error"].clone();
                    }
                    self.ended.insert(id.to_owned(), json!(now));
                }
                Ok(json!(true))
            }
            "task_gone" => {
                let now = num(&r["now"])?;
                let mut ended = Vec::new();
                for (id, row) in &mut self.tasks {
                    if row["module"] == r["module"] && row["state"] == "running" {
                        row["state"] = json!("failed");
                        row["error"] = r["error"].clone();
                        self.ended.insert(id.clone(), json!(now));
                        ended.push(id.clone());
                    }
                }
                Ok(json!(ended))
            }
            "run_start" => {
                let id = strv(&r["id"])?;
                let cutoff = num(&r["cutoff"])?;
                let ids: Vec<_> = self
                    .runs
                    .iter()
                    .filter(|(_, v)| v["ended"].as_f64().is_some_and(|x| x < cutoff))
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in &ids {
                    self.runs.shift_remove(k);
                }
                if self.runs.len() >= COUNT || self.runs.contains_key(id) {
                    return Err(libc::ENOSPC);
                }
                self.runs.insert(
                    id.to_owned(),
                    json!({"module":strv(&r["module"])?,"ended":false}),
                );
                Ok(json!(ids))
            }
            "run_own" | "run_active" | "run_end" => {
                let id = strv(&r["id"])?;
                let Some(row) = self.runs.get_mut(id) else {
                    return Ok(json!(false));
                };
                if row["module"] != r["module"] {
                    return Ok(json!(false));
                }
                if op == "run_active" {
                    return Ok(json!(row["ended"] == false));
                }
                if op == "run_end" && row["ended"] == false {
                    row["ended"] = json!(num(&r["now"])?);
                }
                Ok(json!(true))
            }
            "call_begin" => {
                let id = strv(&r["id"])?;
                if self.open.len() >= COUNT || self.open.contains_key(id) {
                    return Err(libc::ENOSPC);
                }
                let n = self.dispatch;
                self.dispatch = self.dispatch.checked_add(1).ok_or(libc::EOVERFLOW)?;
                self.open.insert(id.to_owned(), n);
                Ok(json!(n))
            }
            "call_end" => {
                let id = strv(&r["id"])?;
                let Some(n) = self.open.get(id).copied() else {
                    return Ok(Value::Null);
                };
                if r["dispatch"].as_u64() != Some(n) {
                    return Err(libc::EINVAL);
                }
                self.open.remove(id);
                self.terminals = self.terminals.checked_add(1).ok_or(libc::EOVERFLOW)?;
                Ok(json!(n))
            }
            "status" => Ok(
                json!({"tasks":self.tasks.len(),"runs":self.runs.len(),"open":self.open.len(),"dispatch":self.dispatch,"terminals":self.terminals}),
            ),
            _ => Err(libc::EINVAL),
        }
    }
}
struct Owner {
    root: File,
    _lock: File,
    state: Mutex<Lifecycle>,
}
impl Owner {
    fn new(root_fd: RawFd, lock_fd: RawFd) -> R<Self> {
        let root = dup(root_fd)?;
        let m = root.metadata().map_err(|_| libc::EINVAL)?;
        if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } {
            return Err(libc::EPERM);
        }
        let actual = fs::read_link(format!("/proc/self/fd/{}", root.as_raw_fd()))
            .map_err(|_| libc::EPERM)?;
        let parts: Vec<_> = actual.components().collect();
        if !matches!(parts.as_slice(),[Component::RootDir,Component::Normal(t),Component::Normal(p),Component::Normal(d),Component::Normal(f),Component::Normal(c)] if *t=="tmp"&&p.as_bytes().starts_with(b"talyx-native-market-preview-")&&*d=="host-data"&&*f=="platform"&&*c=="calls")
        {
            return Err(libc::EPERM);
        }
        let data = actual
            .parent()
            .and_then(|v| v.parent())
            .ok_or(libc::EPERM)?;
        let pm =
            fs::symlink_metadata(data.parent().ok_or(libc::EPERM)?).map_err(|_| libc::EPERM)?;
        if !pm.is_dir() || pm.uid() != unsafe { libc::geteuid() } || pm.mode() & 0o777 != 0o700 {
            return Err(libc::EPERM);
        }
        let lock = inherited_lock(lock_fd, data).map_err(|_| libc::EPERM)?;
        Ok(Self {
            root,
            _lock: lock,
            state: Mutex::new(Lifecycle::default()),
        })
    }
    fn connect(&self) -> R<Connection> {
        let root = PathBuf::from(format!("/proc/self/fd/{}", self.root.as_raw_fd()));
        // The only three SQLite filenames admitted, beneath the held original
        // directory and exclusive profile lock. Reject links/foreign inode owners.
        for name in [
            "calls.sqlite3",
            "calls.sqlite3-wal",
            "calls.sqlite3-shm",
            "calls.sqlite3-journal",
        ] {
            match fs::symlink_metadata(root.join(name)) {
                Ok(m) if m.is_file() && m.nlink() == 1 && m.uid() == unsafe { libc::geteuid() } => {
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err(libc::EPERM),
            }
        }
        let db = Connection::open(root.join("calls.sqlite3")).map_err(db_err)?;
        db.busy_timeout(Duration::from_secs(10)).map_err(db_err)?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000; CREATE TABLE IF NOT EXISTS calls (id TEXT PRIMARY KEY, run TEXT, day TEXT NOT NULL, record BLOB NOT NULL); CREATE INDEX IF NOT EXISTS by_run ON calls(run) WHERE run IS NOT NULL; CREATE INDEX IF NOT EXISTS by_day ON calls(day);").map_err(db_err)?;
        Ok(db)
    }
    fn db(&self, r: &Value) -> R<Value> {
        let mut db = self.connect()?;
        match strv(&r["op"])? {
            "append" => {
                let rows = r["rows"].as_array().ok_or(libc::EINVAL)?;
                let tx = db.transaction().map_err(db_err)?;
                for row in rows {
                    let id = strv(&row["id"])?;
                    let day = strv(&row["day"])?;
                    let raw = strv(&row["record"])?;
                    let decoded: Value = serde_json::from_str(raw).map_err(|_| libc::EINVAL)?;
                    if decoded["callId"] != id
                        || decoded["startedAt"].as_str().and_then(|s| s.get(..10)) != Some(day)
                        || decoded["caller"]["run"]["id"] != row["run"]
                    {
                        return Err(libc::EINVAL);
                    }
                    tx.execute(
                        "INSERT OR IGNORE INTO calls VALUES (?, ?, ?, ?)",
                        params![id, row["run"].as_str(), day, raw.as_bytes()],
                    )
                    .map_err(db_err)?;
                }
                tx.commit().map_err(db_err)?;
                Ok(json!(rows.len()))
            }
            "lookup" => {
                let mut out = Vec::new();
                if let Some(run) = r["run"].as_str() {
                    let mut stmt=db.prepare("SELECT record FROM calls WHERE run = ? ORDER BY json_extract(CAST(record AS TEXT), '$._dispatch'), rowid").map_err(db_err)?;
                    let rows = stmt
                        .query_map([run], |r| r.get::<_, Vec<u8>>(0))
                        .map_err(db_err)?;
                    for row in rows {
                        out.push(json!(
                            String::from_utf8(row.map_err(db_err)?).map_err(|_| libc::EINVAL)?
                        ));
                    }
                } else {
                    for id in r["ids"].as_array().ok_or(libc::EINVAL)? {
                        let row: Option<Vec<u8>> = db
                            .query_row("SELECT record FROM calls WHERE id = ?", [strv(id)?], |r| {
                                r.get(0)
                            })
                            .optional()
                            .map_err(db_err)?;
                        out.push(match row {
                            Some(raw) => json!(String::from_utf8(raw).map_err(|_| libc::EINVAL)?),
                            None => Value::Null,
                        });
                    }
                }
                Ok(json!(out))
            }
            "sweep" => {
                let n = db
                    .execute("DELETE FROM calls WHERE day < ?", [strv(&r["cutoff"])?])
                    .map_err(db_err)?;
                Ok(json!(n))
            }
            _ => Err(libc::EINVAL),
        }
    }
}
#[unsafe(no_mangle)]
extern "C" fn talyx_host_records_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
extern "C" fn talyx_host_records_open(root: RawFd, lock: RawFd) -> *mut Owner {
    Owner::new(root, lock)
        .map(|v| Box::into_raw(Box::new(v)))
        .unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
unsafe extern "C" fn talyx_host_records_close(p: *mut Owner) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) })
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn talyx_host_records_call(
    p: *mut Owner,
    domain: u32,
    input: *const u8,
    len: usize,
    output: *mut u8,
    cap: usize,
) -> i64 {
    let result = (|| {
        if p.is_null()
            || input.is_null()
            || output.is_null()
            || len == 0
            || len > LIMIT
            || cap > LIMIT
        {
            return Err(libc::EINVAL);
        }
        let r: Value = serde_json::from_slice(unsafe { std::slice::from_raw_parts(input, len) })
            .map_err(|_| libc::EINVAL)?;
        let owner = unsafe { &*p };
        let value = match domain {
            0 => owner.state.lock().map_err(|_| libc::EIO)?.call(&r)?,
            1 => owner.db(&r)?,
            _ => return Err(libc::EINVAL),
        };
        let bytes = serde_json::to_vec(&value).map_err(|_| libc::EINVAL)?;
        if bytes.len() > cap {
            return Err(libc::EFBIG);
        }
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len()) };
        Ok(bytes.len() as i64)
    })();
    result.unwrap_or_else(|e| -(e as i64))
}
