//! State and durable settings.json for the selected owner-private Host.
//! Original declarations, schema validation, ACL, observers and ordering
//! remain with the original Python Host. No arbitrary path or module API.
#![cfg(target_os = "linux")]
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    ffi::CString,
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Component, PathBuf},
    sync::Mutex,
};
use talyx_workspace_recovery::linux_scope::inherited_lock;

const LIMIT: usize = 8 * 1024 * 1024;
const PENDING: usize = 128;
type R<T> = Result<T, i32>;
fn err(e: io::Error) -> i32 {
    e.raw_os_error().unwrap_or(libc::EIO)
}
fn last() -> i32 {
    err(io::Error::last_os_error())
}
fn c(s: &str) -> R<CString> {
    CString::new(s).map_err(|_| libc::EINVAL)
}
fn dup(fd: RawFd) -> R<File> {
    let v = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    if v < 0 {
        Err(last())
    } else {
        Ok(unsafe { File::from_raw_fd(v) })
    }
}
fn open_at(dir: RawFd, name: &CString, flags: i32, mode: u32) -> R<File> {
    let fd = unsafe {
        libc::openat(
            dir,
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            mode,
        )
    };
    if fd < 0 {
        Err(last())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}
fn raw_read(root: &File) -> R<Option<Vec<u8>>> {
    let f = match open_at(
        root.as_raw_fd(),
        &c("settings.json")?,
        libc::O_RDONLY | libc::O_NONBLOCK,
        0,
    ) {
        Ok(f) => f,
        Err(libc::ENOENT) => return Ok(None),
        Err(e) => return Err(e),
    };
    let m = f.metadata().map_err(err)?;
    if !m.is_file() || m.uid() != unsafe { libc::geteuid() } || m.nlink() != 1 {
        return Err(libc::EPERM);
    }
    let mut raw = Vec::new();
    f.take((LIMIT + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(err)?;
    if raw.len() > LIMIT {
        return Err(libc::EFBIG);
    }
    Ok(Some(raw))
}
fn object(v: &Value) -> R<&Map<String, Value>> {
    v.as_object().ok_or(libc::EINVAL)
}
fn obj_mut(v: &mut Value) -> R<&mut Map<String, Value>> {
    v.as_object_mut().ok_or(libc::EINVAL)
}
fn string(v: &Value) -> R<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= 4096)
        .ok_or(libc::EINVAL)
}
fn verify_shape(v: &Value) -> R<()> {
    let top = object(v)?;
    if top.len() != 2 {
        return Err(libc::EINVAL);
    }
    for module in object(&v["global"])?.values() {
        object(module)?;
    }
    for ws in object(&v["workspaces"])?.values() {
        for m in object(ws)?.values() {
            object(m)?;
        }
    }
    Ok(())
}
fn encode(v: &Value) -> R<Vec<u8>> {
    let raw = serde_json::to_vec(v).map_err(|_| libc::EINVAL)?;
    if raw.len() > LIMIT {
        Err(libc::EFBIG)
    } else {
        Ok(raw)
    }
}
fn child<'a>(obj: &'a mut Map<String, Value>, key: &str) -> R<&'a mut Map<String, Value>> {
    obj_mut(
        obj.entry(key.to_owned())
            .or_insert_with(|| Value::Object(Map::new())),
    )
}
struct State {
    root: File,
    _lock: File,
    values: Value,
    disk: Option<Vec<u8>>,
    pending: BTreeMap<u64, Vec<u8>>,
    seq: u64,
    committed: u64,
}
impl State {
    fn new(root_fd: RawFd, lock_fd: RawFd) -> R<Self> {
        let root = dup(root_fd)?;
        let m = root.metadata().map_err(err)?;
        if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } {
            return Err(libc::EPERM);
        }
        let actual = fs::read_link(PathBuf::from(format!("/proc/self/fd/{}", root.as_raw_fd())))
            .map_err(err)?;
        let parts: Vec<_> = actual.components().collect();
        if !matches!(parts.as_slice(),[Component::RootDir,Component::Normal(t),Component::Normal(p),Component::Normal(d),Component::Normal(f)]
            if *t=="tmp"&&p.as_bytes().starts_with(b"talyx-native-market-preview-")&&*d=="host-data"&&*f=="platform")
        {
            return Err(libc::EPERM);
        }
        let data = actual.parent().ok_or(libc::EPERM)?;
        let pm = fs::symlink_metadata(data.parent().ok_or(libc::EPERM)?).map_err(err)?;
        if !pm.is_dir() || pm.uid() != unsafe { libc::geteuid() } || pm.mode() & 0o777 != 0o700 {
            return Err(libc::EPERM);
        }
        let lock = inherited_lock(lock_fd, data).map_err(|_| libc::EPERM)?;
        let disk = raw_read(&root)?;
        let values = match disk.as_ref() {
            Some(raw) => serde_json::from_slice(raw).map_err(|_| libc::EINVAL)?,
            None => json!({"global":{},"workspaces":{}}),
        };
        verify_shape(&values)?;
        Ok(Self {
            root,
            _lock: lock,
            values,
            disk,
            pending: BTreeMap::new(),
            seq: 0,
            committed: 0,
        })
    }
    fn read(&self, r: &Value) -> R<Value> {
        let module = string(&r["module"])?;
        let scope = string(&r["workspaceId"])?;
        let own = self.values["global"].get(module).and_then(Value::as_object);
        let local = self.values["workspaces"]
            .get(scope)
            .and_then(|v| v.get(module))
            .and_then(Value::as_object);
        let mut result = Map::new();
        for spec in r["specs"].as_array().ok_or(libc::EINVAL)? {
            let key = string(&spec["key"])?;
            let global = spec["globalOnly"].as_bool().ok_or(libc::EINVAL)?;
            let default = spec.get("default").ok_or(libc::EINVAL)?;
            let (v, source) = match local.and_then(|m| m.get(key)) {
                Some(v) if scope != "global" && !global => (v, "workspace"),
                _ => match own.and_then(|m| m.get(key)) {
                    Some(v) => (v, "global"),
                    None => (default, "default"),
                },
            };
            result.insert(
                key.to_owned(),
                json!({"value":v,"source":source,"globalOnly":global}),
            );
        }
        Ok(json!({"module":module,"workspaceId":scope,"values":result}))
    }
    fn mutate(&mut self, r: &Value, op: &str) -> R<Value> {
        let mut next = self.values.clone();
        match op {
            "write" => {
                let module = string(&r["module"])?;
                let scope = string(&r["workspaceId"])?;
                let target = if scope == "global" {
                    child(obj_mut(&mut next["global"])?, module)?
                } else {
                    child(child(obj_mut(&mut next["workspaces"])?, scope)?, module)?
                };
                for (k, v) in object(&r["values"])? {
                    target.insert(k.clone(), v.clone());
                }
            }
            "reset" => {
                let module = string(&r["module"])?;
                let scope = string(&r["workspaceId"])?;
                if scope == "global" {
                    return Err(libc::EINVAL);
                }
                let keys = r["keys"].as_array().ok_or(libc::EINVAL)?;
                if let Some(target) = next["workspaces"]
                    .get_mut(scope)
                    .and_then(|v| v.get_mut(module))
                    .and_then(Value::as_object_mut)
                {
                    for k in keys {
                        target.shift_remove(string(k)?);
                    }
                }
            }
            "copy" => {
                let source = string(&r["source"])?;
                let target = string(&r["copy"])?;
                let Some(value) = next["workspaces"].get(source).cloned() else {
                    return Ok(Value::Null);
                };
                obj_mut(&mut next["workspaces"])?.insert(target.to_owned(), value);
            }
            "delete" => {
                let scope = string(&r["workspaceId"])?;
                obj_mut(&mut next["workspaces"])?.shift_remove(scope);
            }
            _ => return Err(libc::EINVAL),
        }
        if self.pending.len() >= PENDING {
            return Err(libc::ENOSPC);
        }
        let raw = encode(&next)?;
        self.seq = self.seq.checked_add(1).ok_or(libc::EOVERFLOW)?;
        self.pending.insert(self.seq, raw);
        self.values = next;
        Ok(json!(self.seq))
    }
    fn commit(&mut self, seq: u64) -> R<Value> {
        if seq <= self.committed || self.pending.keys().next() != Some(&seq) {
            return Err(libc::EAGAIN);
        }
        let raw = self.pending.get(&seq).ok_or(libc::EINVAL)?;
        if raw_read(&self.root)? != self.disk {
            return Err(libc::EAGAIN);
        }
        let dir = self.root.as_raw_fd();
        let temp = c(&format!(
            ".native-settings-{}-{seq}.tmp",
            std::process::id()
        ))?;
        let target = c("settings.json")?;
        let mut file = open_at(
            dir,
            &temp,
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
            0o600,
        )?;
        let outcome = (|| {
            file.write_all(raw).map_err(err)?;
            file.sync_all().map_err(err)?;
            if raw_read(&self.root)? != self.disk {
                return Err(libc::EAGAIN);
            }
            let rc = if self.disk.is_none() {
                unsafe {
                    libc::renameat2(
                        dir,
                        temp.as_ptr(),
                        dir,
                        target.as_ptr(),
                        libc::RENAME_NOREPLACE,
                    )
                }
            } else {
                unsafe { libc::renameat(dir, temp.as_ptr(), dir, target.as_ptr()) }
            };
            if rc != 0 {
                return Err(last());
            }
            self.root.sync_all().map_err(err)?;
            if raw_read(&self.root)?.as_ref() != Some(raw) {
                return Err(libc::EIO);
            }
            Ok(())
        })();
        unsafe { libc::unlinkat(dir, temp.as_ptr(), 0) };
        outcome?;
        self.disk = Some(self.pending.remove(&seq).ok_or(libc::EIO)?);
        self.committed = seq;
        Ok(json!(seq))
    }
    fn call(&mut self, r: &Value) -> R<Value> {
        match string(&r["op"])? {
            "snapshot" => Ok(self.values.clone()),
            "read" => self.read(r),
            op @ ("write" | "reset" | "copy" | "delete") => self.mutate(r, op),
            "commit" => self.commit(r["seq"].as_u64().ok_or(libc::EINVAL)?),
            "abandon" => {
                let seq = r["seq"].as_u64().ok_or(libc::EINVAL)?;
                self.pending.remove(&seq);
                Ok(Value::Null)
            }
            "status" => Ok(
                json!({"pending":self.pending.len(),"committed":self.committed,"lastMutation":self.seq}),
            ),
            _ => Err(libc::EINVAL),
        }
    }
}
struct Settings(Mutex<State>);
#[unsafe(no_mangle)]
extern "C" fn talyx_host_settings_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
extern "C" fn talyx_host_settings_open(root: RawFd, lock: RawFd) -> *mut Settings {
    State::new(root, lock)
        .map(|v| Box::into_raw(Box::new(Settings(Mutex::new(v)))))
        .unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
unsafe extern "C" fn talyx_host_settings_close(p: *mut Settings) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) })
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn talyx_host_settings_call(
    p: *mut Settings,
    input: *const u8,
    len: usize,
    output: *mut u8,
    cap: usize,
) -> i64 {
    let result = (|| {
        if input.is_null() || output.is_null() || len == 0 || len > LIMIT || cap > LIMIT {
            return Err(libc::EINVAL);
        }
        let state = unsafe { p.as_ref() }.ok_or(libc::EINVAL)?;
        let request: Value =
            serde_json::from_slice(unsafe { std::slice::from_raw_parts(input, len) })
                .map_err(|_| libc::EINVAL)?;
        let mut state = state.0.lock().map_err(|_| libc::EIO)?;
        let result = encode(&state.call(&request)?)?;
        if result.len() > cap {
            return Err(libc::ENOSPC);
        }
        unsafe { std::ptr::copy_nonoverlapping(result.as_ptr(), output, result.len()) }
        Ok(result.len() as i64)
    })();
    result.unwrap_or_else(|e| -i64::from(e))
}
