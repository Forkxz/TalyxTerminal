//! Linux disposable product only. The original Host authorizes, validates,
//! serializes, orders and publishes. This library owns only its two physical
//! repository domains: workspaces.json and snapshots/*.json under an exact
//! original held data-root flock. No generic filesystem ABI.
#![cfg(target_os = "linux")]
use std::{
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
type R<T> = Result<T, i32>;
fn errno(e: io::Error) -> i32 {
    e.raw_os_error().unwrap_or(libc::EIO)
}
fn last() -> i32 {
    errno(io::Error::last_os_error())
}
fn c(s: &[u8]) -> R<CString> {
    CString::new(s).map_err(|_| libc::EINVAL)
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
fn fd_path(fd: RawFd) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{fd}"))
}
fn dup(fd: RawFd) -> R<File> {
    let v = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    if v < 0 {
        Err(last())
    } else {
        Ok(unsafe { File::from_raw_fd(v) })
    }
}
fn directory(file: &File) -> R<()> {
    let m = file.metadata().map_err(errno)?;
    if m.is_dir() && m.uid() == unsafe { libc::geteuid() } {
        Ok(())
    } else {
        Err(libc::EPERM)
    }
}
fn regular(file: &File) -> R<()> {
    let m = file.metadata().map_err(errno)?;
    if m.is_file() && m.uid() == unsafe { libc::geteuid() } && m.nlink() == 1 {
        Ok(())
    } else {
        Err(libc::EPERM)
    }
}
fn snapshot_name(name: &[u8], write: bool) -> R<CString> {
    if name.len() < 6
        || name.len() > 255
        || !name.ends_with(b".json")
        || name.contains(&b'/')
        || name.contains(&0)
        || (write
            && (name.len() != 37
                || !name[..32]
                    .iter()
                    .all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(x))))
    {
        return Err(libc::EINVAL);
    }
    c(name)
}
struct State {
    root: File,
    snapshots: File,
    _lock: File,
    seq: u64,
}
impl State {
    fn new(root_fd: RawFd, lock_fd: RawFd) -> R<Self> {
        let root = dup(root_fd)?;
        directory(&root)?;
        let actual = fs::read_link(fd_path(root.as_raw_fd())).map_err(errno)?;
        let parts: Vec<_> = actual.components().collect();
        if !matches!(parts.as_slice(),[Component::RootDir,Component::Normal(t),Component::Normal(p),Component::Normal(d),Component::Normal(f)]
            if *t=="tmp" && p.as_bytes().starts_with(b"talyx-native-market-preview-") && *d=="host-data" && *f=="platform")
        {
            return Err(libc::EPERM);
        }
        let data = actual.parent().ok_or(libc::EPERM)?;
        let private = data.parent().ok_or(libc::EPERM)?;
        let pm = fs::symlink_metadata(private).map_err(errno)?;
        if !pm.is_dir() || pm.uid() != unsafe { libc::geteuid() } || pm.mode() & 0o777 != 0o700 {
            return Err(libc::EPERM);
        }
        let lock = inherited_lock(lock_fd, data).map_err(|_| libc::EPERM)?;
        let name = c(b"snapshots")?;
        if unsafe { libc::mkdirat(root.as_raw_fd(), name.as_ptr(), 0o700) } != 0
            && last() != libc::EEXIST
        {
            return Err(last());
        }
        let snapshots = open_at(
            root.as_raw_fd(),
            &name,
            libc::O_DIRECTORY | libc::O_RDONLY,
            0,
        )?;
        directory(&snapshots)?;
        Ok(Self {
            root,
            snapshots,
            _lock: lock,
            seq: 0,
        })
    }
    fn location(&self, domain: u32, name: &[u8], write: bool) -> R<(RawFd, CString)> {
        match domain {
            0 if name.is_empty() => Ok((self.root.as_raw_fd(), c(b"workspaces.json")?)),
            1 => Ok((self.snapshots.as_raw_fd(), snapshot_name(name, write)?)),
            _ => Err(libc::EINVAL),
        }
    }
    fn read_at(dir: RawFd, name: &CString) -> R<Vec<u8>> {
        let f = open_at(dir, name, libc::O_RDONLY | libc::O_NONBLOCK, 0)?;
        regular(&f)?;
        let mut out = Vec::new();
        f.take((LIMIT + 1) as u64)
            .read_to_end(&mut out)
            .map_err(errno)?;
        if out.len() > LIMIT {
            return Err(libc::EFBIG);
        }
        Ok(out)
    }
    fn names(&self) -> R<Vec<u8>> {
        let mut names = vec![];
        for ent in fs::read_dir(fd_path(self.snapshots.as_raw_fd())).map_err(errno)? {
            let ent = ent.map_err(errno)?;
            let n = ent.file_name();
            let raw = n.as_bytes();
            if raw.ends_with(b".json") {
                names.push(raw.to_vec())
            }
        }
        names.sort();
        let mut buf = Vec::new();
        for n in names {
            if buf.len() + n.len() + 1 > LIMIT {
                return Err(libc::EFBIG);
            }
            buf.extend(n);
            buf.push(0);
        }
        Ok(buf)
    }
    fn verify(dir: RawFd, name: &CString, expected: Option<&[u8]>) -> R<()> {
        match (Self::read_at(dir, name), expected) {
            (Ok(actual), Some(expected)) if actual == expected => Ok(()),
            (Err(libc::ENOENT), None) => Ok(()),
            (Err(e), _) if e != libc::ENOENT => Err(e),
            _ => Err(libc::EAGAIN),
        }
    }
    fn replace(&mut self, domain: u32, name: &[u8], expected: Option<&[u8]>, data: &[u8]) -> R<()> {
        let (dir, name) = self.location(domain, name, true)?;
        Self::verify(dir, &name, expected)?;
        self.seq = self.seq.checked_add(1).ok_or(libc::EOVERFLOW)?;
        let temp =
            c(format!(".native-workspace-{}-{}.tmp", std::process::id(), self.seq).as_bytes())?;
        let mut file = open_at(
            dir,
            &temp,
            libc::O_WRONLY | libc::O_EXCL | libc::O_CREAT,
            0o600,
        )?;
        let outcome = (|| {
            file.write_all(data).map_err(errno)?;
            // Original atomic replacement holds the same authorized Host lock.
            // Stronger file/directory sync is confined to selected profile.
            file.sync_all().map_err(errno)?;
            Self::verify(dir, &name, expected)?;
            let rc = if expected.is_none() {
                unsafe {
                    libc::renameat2(
                        dir,
                        temp.as_ptr(),
                        dir,
                        name.as_ptr(),
                        libc::RENAME_NOREPLACE,
                    )
                }
            } else {
                unsafe { libc::renameat(dir, temp.as_ptr(), dir, name.as_ptr()) }
            };
            if rc != 0 {
                return Err(last());
            }
            let directory = if domain == 0 {
                &self.root
            } else {
                &self.snapshots
            };
            directory.sync_all().map_err(errno)?;
            Self::verify(dir, &name, Some(data))
        })();
        unsafe { libc::unlinkat(dir, temp.as_ptr(), 0) };
        outcome
    }
    fn remove(&self, name: &[u8], expected: &[u8]) -> R<()> {
        let (dir, name) = self.location(1, name, true)?;
        Self::verify(dir, &name, Some(expected))?;
        if unsafe { libc::unlinkat(dir, name.as_ptr(), 0) } != 0 {
            return Err(last());
        }
        self.snapshots.sync_all().map_err(errno)?;
        Self::verify(dir, &name, None)
    }
}
struct Repository(Mutex<State>);
fn result<T>(r: R<T>, f: impl FnOnce(T) -> i64) -> i64 {
    match r {
        Ok(v) => f(v),
        Err(e) => -i64::from(e),
    }
}
unsafe fn bytes<'a>(p: *const u8, n: usize) -> R<&'a [u8]> {
    if n > LIMIT || p.is_null() && n != 0 {
        return Err(libc::EINVAL);
    }
    Ok(if n == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(p, n) }
    })
}
unsafe fn handle<'a>(p: *mut Repository) -> R<&'a Repository> {
    unsafe { p.as_ref() }.ok_or(libc::EINVAL)
}
#[unsafe(no_mangle)]
extern "C" fn talyx_workspace_repo_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
extern "C" fn talyx_workspace_repo_open(root: RawFd, lock: RawFd) -> *mut Repository {
    State::new(root, lock)
        .map(|s| Box::into_raw(Box::new(Repository(Mutex::new(s)))))
        .unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
unsafe extern "C" fn talyx_workspace_repo_close(p: *mut Repository) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(p) })
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn talyx_workspace_repo_read(
    p: *mut Repository,
    domain: u32,
    name: *const u8,
    n: usize,
    out: *mut u8,
    cap: usize,
) -> i64 {
    let r = (|| {
        let repo = unsafe { handle(p) }?;
        let state = repo.0.lock().map_err(|_| libc::EIO)?;
        let name = unsafe { bytes(name, n) }?;
        let data = if domain == 2 && name.is_empty() {
            state.names()?
        } else {
            let (dir, name) = state.location(domain, name, false)?;
            State::read_at(dir, &name)?
        };
        if data.len() > cap || out.is_null() && !data.is_empty() {
            return Err(libc::ENOSPC);
        }
        if !data.is_empty() {
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len()) }
        }
        Ok(data.len())
    })();
    result(r, |n| n as i64)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn talyx_workspace_repo_replace(
    p: *mut Repository,
    domain: u32,
    name: *const u8,
    n: usize,
    old: *const u8,
    old_len: i64,
    new: *const u8,
    new_len: usize,
) -> i64 {
    let r = (|| {
        let repo = unsafe { handle(p) }?;
        let mut state = repo.0.lock().map_err(|_| libc::EIO)?;
        let name = unsafe { bytes(name, n) }?;
        let expected = if old_len == -1 {
            None
        } else if old_len >= 0 {
            Some(unsafe { bytes(old, old_len as usize) }?)
        } else {
            return Err(libc::EINVAL);
        };
        let data = unsafe { bytes(new, new_len) }?;
        state.replace(domain, name, expected, data)
    })();
    result(r, |()| 0)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn talyx_workspace_repo_remove(
    p: *mut Repository,
    name: *const u8,
    n: usize,
    old: *const u8,
    old_len: usize,
) -> i64 {
    let r = (|| {
        let repo = unsafe { handle(p) }?;
        let state = repo.0.lock().map_err(|_| libc::EIO)?;
        state.remove(unsafe { bytes(name, n) }?, unsafe { bytes(old, old_len) }?)
    })();
    result(r, |()| 0)
}
