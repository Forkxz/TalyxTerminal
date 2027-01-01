//! Shared Linux disposable profile scope and exact inherited original flock.
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf},
};
type Result<T> = std::result::Result<T, &'static str>;
#[derive(Clone, Copy)]
pub enum DisposableDirectory {
    Platform,
    ChartDatabase,
}

pub fn owned_directory(fd: RawFd, scope: DisposableDirectory) -> Result<(File, PathBuf)> {
    let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    if dup < 0 {
        return Err("Cannot duplicate disposable directory fd");
    }
    let dir = unsafe { File::from_raw_fd(dup) };
    let info = dir.metadata().map_err(|_| "Invalid directory fd")?;
    let uid = unsafe { libc::geteuid() };
    if !info.is_dir() || info.uid() != uid {
        return Err("Not an owned disposable directory");
    }
    let actual = fs::read_link(format!("/proc/self/fd/{}", dir.as_raw_fd()))
        .map_err(|_| "No inherited directory identity")?;
    let parts: Vec<_> = actual.components().collect();
    let profile = match (scope, parts.as_slice()) {
        (
            DisposableDirectory::Platform,
            [
                Component::RootDir,
                Component::Normal(t),
                Component::Normal(p),
                Component::Normal(d),
                Component::Normal(f),
            ],
        ) if *t == "tmp" && *d == "data" && *f == "platform" => p,
        (
            DisposableDirectory::ChartDatabase,
            [
                Component::RootDir,
                Component::Normal(t),
                Component::Normal(p),
                Component::Normal(d),
                Component::Normal(m),
                Component::Normal(c),
            ],
        ) if *t == "tmp" && *d == "data" && *m == "modules" && *c == "chart" => p,
        _ => return Err("Non-disposable directory fd refused"),
    };
    if !profile
        .to_str()
        .is_some_and(|v| v.starts_with("talyx-native-dirty-recovery-"))
    {
        return Err("Non-disposable profile refused");
    }
    let private = Path::new("/tmp").join(profile);
    let owner = fs::symlink_metadata(&private).map_err(|_| "Private parent unavailable")?;
    if !owner.is_dir() || owner.uid() != uid || owner.mode() & 0o777 != 0o700 {
        return Err("Private fixture parent required");
    }
    Ok((dir, private.join("data")))
}

/// Inherit the exact original flock open-file-description. A separate
/// lock probe must show contention, and flock on the inherited *same*
/// description must succeed (another independent descriptor cannot).
/// Do not LOCK_UN: parent normally retains the lock; if it is SIGKILLed,
/// the child inherits it until its own exit.
pub fn inherited_lock(fd: RawFd, data_root: &Path) -> Result<File> {
    let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
    if dup < 0 {
        return Err("Cannot duplicate original profile lock");
    }
    let lock = unsafe { File::from_raw_fd(dup) };
    let actual = fs::read_link(format!("/proc/self/fd/{}", lock.as_raw_fd()))
        .map_err(|_| "No original lock identity")?;
    let expected = data_root.join("host/host.lock");
    if actual != expected {
        return Err("Foreign original profile lock");
    }
    let info = lock
        .metadata()
        .map_err(|_| "Original lock metadata unavailable")?;
    if !info.is_file() || info.uid() != unsafe { libc::geteuid() } || info.nlink() != 1 {
        return Err("Original lock is not owned regular file");
    }
    let probe = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&expected)
        .map_err(|_| "Cannot probe original profile lock")?;
    let pinfo = probe
        .metadata()
        .map_err(|_| "Profile lock probe unavailable")?;
    if pinfo.dev() != info.dev() || pinfo.ino() != info.ino() {
        return Err("Original profile lock inode changed");
    }
    let status = unsafe { libc::flock(probe.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if status == 0 {
        // Independent probe acquired an unlocked file. Dropping the
        // probe releases only this separate description; refuse.
        return Err("Original profile lock was not held");
    }
    if !matches!(
        io::Error::last_os_error().raw_os_error(),
        Some(libc::EWOULDBLOCK) | Some(libc::EACCES)
    ) {
        return Err("Original profile lock contention unverified");
    }
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("Inherited descriptor does not own original profile lock");
    }
    Ok(lock)
}
