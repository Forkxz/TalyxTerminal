//! Bounded Linux disposable recovery-file replacement, not a generic writer.
//! The original executor must hold the existing profile lock and authorize
//! the exact domain transition. An inherited platform dirfd is the only
//! filesystem scope; targets are fixed recovery-file names, not paths.
#[cfg(target_os = "linux")]
mod linux {
    use serde::{Deserialize, Serialize};
    use std::{
        ffi::CString,
        fs::{self, File, OpenOptions},
        io::{self, Read, Write},
        os::{
            fd::{AsRawFd, FromRawFd, RawFd},
            unix::fs::{MetadataExt, OpenOptionsExt},
        },
        path::{Component, Path, PathBuf},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use talyx_workspace_recovery::sha256;

    const MAX_HEADER: usize = 4096;
    // Original DirtyJournal <=32 MiB; its base64 terminal archive can exceed
    // that. This remains a strict upper bound, not an unbounded file API.
    const MAX_FILE: usize = 64 * 1024 * 1024;
    const ALLOWED: [&str; 5] = [
        "native-dirty-save-fixture.json",
        "native-save-fence.json",
        "native-dirty-save-decision.json",
        "recovery-fixture-plan.json",
        "release-fixture-history.json",
    ];
    type Result<T> = std::result::Result<T, &'static str>;

    #[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
    #[serde(deny_unknown_fields)]
    struct Image {
        length: usize,
        sha256: String,
    }
    impl Image {
        fn valid(&self) -> bool {
            (1..=MAX_FILE).contains(&self.length)
                && self.sha256.len() == 64
                && self
                    .sha256
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        }
        fn of(bytes: &[u8]) -> Self {
            Self {
                length: bytes.len(),
                sha256: sha256(bytes),
            }
        }
    }

    #[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
    #[serde(rename_all = "kebab-case")]
    enum Hold {
        AfterTempSync,
        AfterRename,
        AfterDirectorySync,
    }
    impl Hold {
        fn label(self) -> &'static str {
            match self {
                Self::AfterTempSync => "after-temp-sync",
                Self::AfterRename => "after-rename",
                Self::AfterDirectorySync => "after-directory-sync",
            }
        }
    }
    #[derive(Debug, Deserialize, Serialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Request {
        version: u32,
        directory_fd: i32,
        lock_fd: i32,
        name: String,
        expected_old: Option<Image>,
        new_image: Image,
        // Explicit disposable process-kill probe only. The real executor
        // always sends null; no recovery token enters this subprocess.
        hold: Option<Hold>,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Response {
        version: u32,
        request_sha256: String,
        image: Image,
    }

    fn canonical<T: Serialize>(value: &T) -> Result<Vec<u8>> {
        let value = serde_json::to_value(value).map_err(|_| "Invalid request value")?;
        serde_json::to_vec(&value).map_err(|_| "Invalid request encoding")
    }

    fn parse(raw: &[u8]) -> Result<(Request, &[u8])> {
        let split = raw
            .iter()
            .take(MAX_HEADER + 1)
            .position(|b| *b == b'\n')
            .ok_or("Missing bounded request header")?;
        let (header, body_with_newline) = raw.split_at(split);
        let body = &body_with_newline[1..];
        let request: Request = serde_json::from_slice(header).map_err(|_| "Request schema")?;
        if canonical(&request)? != header
            || request.version != 1
            || !ALLOWED.contains(&request.name.as_str())
            || request.directory_fd < 3
            || request.lock_fd < 3
            || request.lock_fd == request.directory_fd
            || !request.new_image.valid()
            || request.expected_old.as_ref().is_some_and(|i| !i.valid())
            || Image::of(body) != request.new_image
        {
            return Err("Noncanonical, invalid or mismatched persistence request");
        }
        Ok((request, body))
    }

    fn owned_directory(fd: RawFd) -> Result<(File, PathBuf)> {
        // SAFETY: dup returns a new owned descriptor or negative errno. No
        // incoming descriptor ownership is assumed by this program.
        let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
        if dup < 0 {
            return Err("Cannot duplicate platform directory fd");
        }
        let dir = unsafe { File::from_raw_fd(dup) };
        let info = dir.metadata().map_err(|_| "Invalid directory fd")?;
        let uid = unsafe { libc::geteuid() };
        if !info.is_dir() || info.uid() != uid {
            return Err("Not an owned platform directory");
        }
        // Restrict this fixture binary itself to the original stopped-profile
        // test path shape. The outer executor also independently proves the
        // private profile and actual OS lock; this is not a general capability.
        let actual = fs::read_link(format!("/proc/self/fd/{}", dir.as_raw_fd()))
            .map_err(|_| "No inherited directory identity")?;
        let parts: Vec<_> = actual.components().collect();
        let valid = match parts.as_slice() {
            [
                Component::RootDir,
                Component::Normal(t),
                Component::Normal(profile),
                Component::Normal(data),
                Component::Normal(platform),
            ] => {
                *t == "tmp"
                    && *data == "data"
                    && *platform == "platform"
                    && profile
                        .to_str()
                        .is_some_and(|v| v.starts_with("talyx-native-dirty-recovery-"))
            }
            _ => false,
        };
        if !valid {
            return Err("Non-disposable directory fd refused");
        }
        let profile = actual
            .parent()
            .and_then(Path::parent)
            .ok_or("Missing private parent")?;
        let owner = fs::symlink_metadata(profile).map_err(|_| "Private parent unavailable")?;
        if !owner.is_dir() || owner.uid() != uid || owner.mode() & 0o777 != 0o700 {
            return Err("Private fixture parent required");
        }
        Ok((dir, actual))
    }

    /// Inherit the exact original flock open-file-description. A separate
    /// lock probe must show contention, and flock on the inherited *same*
    /// description must succeed (another independent descriptor cannot).
    /// Do not LOCK_UN: parent normally retains the lock; if it is SIGKILLed,
    /// the child inherits it until its own exit.
    fn inherited_lock(fd: RawFd, platform: &Path) -> Result<File> {
        let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
        if dup < 0 {
            return Err("Cannot duplicate original profile lock");
        }
        let lock = unsafe { File::from_raw_fd(dup) };
        let actual = fs::read_link(format!("/proc/self/fd/{}", lock.as_raw_fd()))
            .map_err(|_| "No original lock identity")?;
        let expected = platform
            .parent()
            .ok_or("No data root")?
            .join("host/host.lock");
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

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Observed {
        image: Image,
        device: u64,
        inode: u64,
        mtime: i64,
        mtime_nsec: i64,
        ctime: i64,
        ctime_nsec: i64,
    }
    fn inspect(dir: RawFd, name: &CString) -> Result<Option<Observed>> {
        // SAFETY: dir is an owned directory, name is a NUL-terminated
        // single allowed basename. NONBLOCK avoids a FIFO wait before fstat.
        let fd = unsafe {
            libc::openat(
                dir,
                name.as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK,
            )
        };
        if fd < 0 {
            return if io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
                Ok(None)
            } else {
                Err("Target open refused")
            };
        }
        let mut file = unsafe { File::from_raw_fd(fd) };
        let info = file.metadata().map_err(|_| "Target metadata unavailable")?;
        if !info.is_file()
            || info.uid() != unsafe { libc::geteuid() }
            || info.nlink() != 1
            || info.len() == 0
            || info.len() > MAX_FILE as u64
        {
            return Err("Target is not a bounded owned single-link regular file");
        }
        let mut raw = Vec::new();
        (&mut file)
            .take((MAX_FILE + 1) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| "Target read failed")?;
        let later = file.metadata().map_err(|_| "Target metadata unavailable")?;
        if raw.len() != info.len() as usize
            || later.len() != info.len()
            || later.dev() != info.dev()
            || later.ino() != info.ino()
            || later.mtime() != info.mtime()
            || later.mtime_nsec() != info.mtime_nsec()
            || later.ctime() != info.ctime()
            || later.ctime_nsec() != info.ctime_nsec()
            || later.nlink() != 1
        {
            return Err("Target changed during exact read");
        }
        Ok(Some(Observed {
            image: Image::of(&raw),
            device: info.dev(),
            inode: info.ino(),
            mtime: info.mtime(),
            mtime_nsec: info.mtime_nsec(),
            ctime: info.ctime(),
            ctime_nsec: info.ctime_nsec(),
        }))
    }

    struct Temp {
        dir: RawFd,
        name: CString,
        renamed: bool,
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            if !self.renamed {
                // Only this invocation's create-exclusive sibling, never a
                // user file, another temp or a previous crash orphan.
                unsafe {
                    libc::unlinkat(self.dir, self.name.as_ptr(), 0);
                }
            }
        }
    }
    fn hold(request: Option<Hold>, boundary: Hold) -> Result<()> {
        if request == Some(boundary) {
            println!("FIXTURE_RUST_PERSIST_HOLD {}", boundary.label());
            io::stdout()
                .flush()
                .map_err(|_| "Cannot publish fault boundary")?;
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        Ok(())
    }

    fn persist(r: &Request, bytes: &[u8]) -> Result<()> {
        let (dir, actual) = owned_directory(r.directory_fd)?;
        let _lock = inherited_lock(r.lock_fd, &actual)?;
        let fd = dir.as_raw_fd();
        let name = CString::new(r.name.as_str()).map_err(|_| "Bad target name")?;
        let original = inspect(fd, &name)?;
        if original.as_ref().map(|v| &v.image) != r.expected_old.as_ref() {
            return Err("Expected old image differs");
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "Clock unavailable")?
            .as_nanos();
        let temp = CString::new(format!(
            ".talyx-rust-persist-{}-{nanos}.tmp",
            std::process::id()
        ))
        .map_err(|_| "Invalid temporary name")?;
        // SAFETY: unique sibling, exclusive/no-follow, owned dirfd.
        let temporary_fd = unsafe {
            libc::openat(
                fd,
                temp.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                0o600,
            )
        };
        if temporary_fd < 0 {
            return Err("Cannot create exclusive temporary file");
        }
        let mut guard = Temp {
            dir: fd,
            name: temp,
            renamed: false,
        };
        let mut file = unsafe { File::from_raw_fd(temporary_fd) };
        file.write_all(bytes)
            .map_err(|_| "Temporary write failed")?;
        file.sync_all().map_err(|_| "Temporary fsync failed")?;
        hold(r.hold, Hold::AfterTempSync)?;
        // Original HostInstance lock excludes actual ordinary writers.
        // Re-read exact old bytes and inode metadata immediately before
        // replacement; this is cooperative-lock CAS, not a claim of an
        // atomic content-CAS against arbitrary malicious same-UID writers.
        if inspect(fd, &name)? != original {
            return Err("Expected old image changed");
        }
        let result = unsafe {
            if original.is_none() {
                // Linux no-replace namespace CAS for absence.
                libc::syscall(
                    libc::SYS_renameat2,
                    fd,
                    guard.name.as_ptr(),
                    fd,
                    name.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            } else {
                // Same owned directory, never cross-device copy.
                libc::renameat(fd, guard.name.as_ptr(), fd, name.as_ptr()) as libc::c_long
            }
        };
        if result != 0 {
            return Err("Atomic target replacement failed");
        }
        guard.renamed = true;
        hold(r.hold, Hold::AfterRename)?;
        dir.sync_all()
            .map_err(|_| "Directory fsync failed; outcome not acknowledged")?;
        hold(r.hold, Hold::AfterDirectorySync)?;
        if inspect(fd, &name)?.as_ref().map(|v| &v.image) != Some(&r.new_image) {
            return Err("Persisted image differs; no acknowledgement");
        }
        Ok(())
    }

    pub fn run() -> Result<()> {
        if std::env::args_os().len() != 1 {
            return Err("No path arguments accepted");
        }
        let mut raw = Vec::new();
        io::stdin()
            .take((MAX_FILE + MAX_HEADER + 2) as u64)
            .read_to_end(&mut raw)
            .map_err(|_| "Cannot read bounded request")?;
        if raw.len() > MAX_FILE + MAX_HEADER + 1 {
            return Err("Oversized request");
        }
        let (request, body) = parse(&raw)?;
        persist(&request, body)?;
        let response = Response {
            version: 1,
            request_sha256: sha256(&raw),
            image: request.new_image,
        };
        let output = serde_json::to_vec(&response).map_err(|_| "Cannot encode acknowledgement")?;
        io::stdout()
            .lock()
            .write_all(&output)
            .map_err(|_| "Cannot write acknowledgement")?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn strict_hash_allowlist_and_canonical_header() {
            let bytes = b"{\"ok\":true}";
            let mut req = Request {
                version: 1,
                directory_fd: 3,
                lock_fd: 4,
                name: ALLOWED[0].into(),
                expected_old: None,
                new_image: Image::of(bytes),
                hold: None,
            };
            let wire = |r: &Request| {
                let mut raw = canonical(r).unwrap();
                raw.push(b'\n');
                raw.extend(bytes);
                raw
            };
            assert_eq!(parse(&wire(&req)).unwrap().1, bytes);
            req.name = "../outside".into();
            assert!(parse(&wire(&req)).is_err());
            req.name = ALLOWED[0].into();
            req.new_image.sha256 = "0".repeat(64);
            assert!(parse(&wire(&req)).is_err());
        }
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match linux::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Rust fixture persistence refused: {error}");
            std::process::ExitCode::from(2)
        }
    }
}
#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("Rust fixture persistence requires Linux directory-fd semantics");
    std::process::ExitCode::from(2)
}
