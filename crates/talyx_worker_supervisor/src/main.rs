//! Dedicated disposable Linux SDK worker executor. No catalog IPC, shell,
//! generic argv, network listener, or business-module protocol.
#[cfg(target_os = "linux")]
mod linux {
    use std::{
        env, fs, io,
        os::unix::{fs::MetadataExt, process::CommandExt},
        path::Path,
        process::{Command, Stdio},
    };
    const REFUSED: i32 = 125;
    const DISARM: u8 = b'D';
    fn refuse() -> ! {
        eprintln!("Native fixture worker launch refused");
        std::process::exit(REFUSED)
    }
    // The wrapper and guardian inhabit the original owned group. The
    // guardian itself prevents reuse of its group number; never signal
    // an arbitrary numeric group supplied by a caller.
    unsafe extern "C" fn parent_gone(_: libc::c_int) {
        unsafe {
            libc::kill(0, libc::SIGKILL);
            libc::_exit(REFUSED);
        }
    }
    fn own_group() -> libc::pid_t {
        let pid = unsafe { libc::getpid() };
        if pid <= 1 || unsafe { libc::getpgrp() } != pid || unsafe { libc::getsid(0) } != pid {
            refuse()
        }
        pid
    }
    fn verify_sealed(argv0: &std::ffi::OsStr) {
        let Some(fd) = argv0
            .to_str()
            .and_then(|s| s.strip_prefix("/proc/self/fd/"))
            .and_then(|s| s.parse::<libc::c_int>().ok())
            .filter(|fd| *fd >= 3)
        else {
            refuse()
        };
        let seals =
            libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
        let actual = unsafe { libc::fcntl(fd, libc::F_GET_SEALS) };
        if actual < 0 || actual & seals != seals {
            refuse()
        }
        let Ok(executable) = fs::metadata("/proc/self/exe") else {
            refuse()
        };
        let Ok(intended) = fs::metadata(format!("/proc/self/fd/{fd}")) else {
            refuse()
        };
        if (executable.dev(), executable.ino()) != (intended.dev(), intended.ino()) {
            refuse()
        }
        unsafe { libc::close(fd) };
    }
    fn guard_parent(parent: libc::pid_t) {
        if parent <= 1 || unsafe { libc::getppid() } != parent {
            refuse()
        }
        unsafe {
            let mut signals: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut signals);
            libc::sigaddset(&mut signals, libc::SIGUSR1);
            if libc::sigprocmask(libc::SIG_UNBLOCK, &signals, std::ptr::null_mut()) != 0
                || libc::signal(libc::SIGUSR1, parent_gone as *const () as usize) == libc::SIG_ERR
                || libc::signal(libc::SIGTERM, libc::SIG_DFL) == libc::SIG_ERR
                || libc::signal(libc::SIGCHLD, libc::SIG_DFL) == libc::SIG_ERR
                || libc::prctl(
                    libc::PR_SET_PDEATHSIG,
                    libc::SIGUSR1 as libc::c_ulong,
                    0,
                    0,
                    0,
                ) != 0
                || libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1 as libc::c_ulong, 0, 0, 0) != 0
                || libc::getppid() != parent
            {
                refuse()
            }
        }
    }
    // Guardian is a group witness, not an external kill agent. On
    // abrupt wrapper death its private CLOEXEC pipe closes. Child uses
    // only async-signal-safe syscalls, no logging/env inspection.
    fn guardian(
        group: libc::pid_t,
        receipt_fd: libc::c_int,
        stop: libc::c_int,
        ack: libc::c_int,
    ) -> (libc::pid_t, libc::c_int) {
        let mut pipe = [-1; 2];
        if unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            refuse()
        }
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            unsafe {
                libc::close(pipe[1]);
                libc::close(receipt_fd);
                libc::close(stop);
                libc::close(ack);
                libc::close(0);
                libc::close(1);
                libc::close(2);
                if libc::getpgrp() != group
                    || libc::getsid(0) != group
                    || libc::signal(libc::SIGTERM, libc::SIG_IGN) == libc::SIG_ERR
                {
                    libc::_exit(REFUSED)
                }
                let mut byte = 0u8;
                loop {
                    let result = libc::read(pipe[0], (&mut byte as *mut u8).cast(), 1);
                    if result == 1 && byte == DISARM {
                        libc::_exit(0)
                    }
                    if result < 0 && *libc::__errno_location() == libc::EINTR {
                        continue;
                    }
                    libc::kill(0, libc::SIGKILL);
                    libc::_exit(REFUSED);
                }
            }
        }
        unsafe { libc::close(pipe[0]) };
        if pid < 0 {
            unsafe { libc::close(pipe[1]) };
            refuse()
        }
        (pid, pipe[1])
    }
    // Only kernel identity metadata for known parent and directly
    // owned child PIDs, never command line or environment.
    fn identity(pid: libc::pid_t) -> Option<(libc::pid_t, libc::pid_t, libc::pid_t, u64)> {
        let raw = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let fields = raw
            .rsplit_once(") ")?
            .1
            .split_whitespace()
            .collect::<Vec<_>>();
        if matches!(*fields.first()?, "Z" | "X" | "x") {
            return None;
        }
        Some((
            fields.get(1)?.parse().ok()?,
            fields.get(2)?.parse().ok()?,
            fields.get(3)?.parse().ok()?,
            fields.get(19)?.parse().ok()?,
        ))
    }
    fn pipe_fd(arg: &std::ffi::OsStr, access: libc::c_int) -> libc::c_int {
        let Some(fd) = arg
            .to_str()
            .and_then(|v| v.parse::<libc::c_int>().ok())
            .filter(|fd| *fd >= 3)
        else {
            refuse()
        };
        unsafe {
            let mut st: libc::stat = std::mem::zeroed();
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if libc::fstat(fd, &mut st) != 0
                || st.st_mode & libc::S_IFMT != libc::S_IFIFO
                || flags < 0
                || flags & libc::O_ACCMODE != access
                || flags & libc::O_NONBLOCK == 0
                || libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) != 0
            {
                refuse();
            }
        }
        fd
    }
    fn generation(arg: &std::ffi::OsStr) -> [u8; 16] {
        let Some(raw) = arg.to_str().filter(|s| {
            s.len() == 32
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }) else {
            refuse()
        };
        let mut generation = [0u8; 16];
        for (i, pair) in raw.as_bytes().chunks_exact(2).enumerate() {
            let Ok(value) = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16) else {
                refuse()
            };
            generation[i] = value;
        }
        generation
    }
    // One fixed-size versioned big-endian receipt. No module name,
    // token, route, environment, credential or worker body.
    fn send_receipt(
        fd: libc::c_int,
        generation: [u8; 16],
        parent: libc::pid_t,
        wrapper: libc::pid_t,
        worker: libc::pid_t,
        guard: libc::pid_t,
    ) {
        let Some((_, _, _, parent_start)) = identity(parent) else {
            fatal_group()
        };
        let Some((ppid, pgid, sid, wrapper_start)) = identity(wrapper) else {
            fatal_group()
        };
        let Some((wppid, wpgid, wsid, worker_start)) = identity(worker) else {
            fatal_group()
        };
        let Some((gppid, gpgid, gsid, guardian_start)) = identity(guard) else {
            fatal_group()
        };
        if (ppid, pgid, sid) != (parent, wrapper, wrapper)
            || (wppid, wpgid, wsid) != (wrapper, wrapper, wrapper)
            || (gppid, gpgid, gsid) != (wrapper, wrapper, wrapper)
            || worker == guard
        {
            fatal_group();
        }
        let mut raw = [0u8; 72];
        raw[..4].copy_from_slice(b"TWLR");
        raw[4] = 1;
        raw[8..24].copy_from_slice(&generation);
        for (i, pid) in [parent, wrapper, worker, guard].into_iter().enumerate() {
            raw[24 + 4 * i..28 + 4 * i].copy_from_slice(&(pid as u32).to_be_bytes());
        }
        for (i, start) in [parent_start, wrapper_start, worker_start, guardian_start]
            .into_iter()
            .enumerate()
        {
            raw[40 + 8 * i..48 + 8 * i].copy_from_slice(&start.to_be_bytes());
        }
        loop {
            let n = unsafe { libc::write(fd, raw.as_ptr().cast(), raw.len()) };
            if n == raw.len() as isize {
                break;
            }
            if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            fatal_group();
        }
        unsafe { libc::close(fd) };
    }

    // One private pipe per generation, exact frame followed by EOF.
    // Malformed/foreign/duplicate input never signals anything.
    #[allow(clippy::too_many_arguments)]
    fn stop_once(
        read: i32,
        ack: i32,
        generation: [u8; 16],
        parent: i32,
        group: i32,
        worker: i32,
        guard: i32,
        known: [Option<(i32, i32, i32, u64)>; 4],
    ) {
        let mut raw = [0u8; 25];
        let mut n = 0;
        loop {
            let count = unsafe { libc::read(read, raw[n..].as_mut_ptr().cast(), raw.len() - n) };
            if count == 0 {
                break;
            }
            if count > 0 {
                n += count as usize;
                if n == raw.len() {
                    break;
                }
                continue;
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                let mut poll = libc::pollfd {
                    fd: read,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let result = unsafe { libc::poll(&mut poll, 1, -1) };
                if result >= 0 || io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
            }
            n = 0;
            break;
        }
        unsafe {
            libc::close(read);
        }
        let valid = n == 24
            && &raw[..8] == b"TWST\x01\0\0\0"
            && raw[8..24] == generation
            && known.iter().all(Option::is_some)
            && known
                == [
                    identity(parent),
                    identity(group),
                    identity(worker),
                    identity(guard),
                ]
            && unsafe {
                libc::getpid() == group
                    && libc::getpgrp() == group
                    && libc::getsid(0) == group
                    && libc::getppid() == parent
            };
        if valid {
            raw[..4].copy_from_slice(b"TWSA");
            // ACK means accepted, not physical completion. Explicit owned
            // stop stays in force even if ACK cannot be delivered.
            loop {
                let result = unsafe { libc::write(ack, raw.as_ptr().cast(), 24) };
                if result < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            unsafe {
                libc::close(ack);
                libc::kill(0, libc::SIGKILL);
            }
            return;
        }
        unsafe {
            libc::close(ack);
        }
    }

    fn wait_pid(pid: libc::pid_t, options: libc::c_int) -> io::Result<(libc::pid_t, i32)> {
        loop {
            let mut status = 0;
            let child = unsafe { libc::waitpid(pid, &mut status, options) };
            if child >= 0 {
                return Ok((child, status));
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }
    fn fatal_group() -> ! {
        unsafe { libc::kill(0, libc::SIGKILL) };
        refuse()
    }
    fn exit_status(status: i32) -> ! {
        if libc::WIFEXITED(status) {
            std::process::exit(libc::WEXITSTATUS(status))
        }
        if libc::WIFSIGNALED(status) {
            let sig = libc::WTERMSIG(status);
            unsafe {
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, sig);
                libc::sigprocmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
                libc::signal(sig, libc::SIG_DFL);
                libc::kill(libc::getpid(), sig);
                libc::_exit(REFUSED);
            }
        }
        refuse()
    }
    pub fn run() -> ! {
        let args = env::args_os().collect::<Vec<_>>();
        if args.len() != 8 || args[1] != "--fixture-worker" || !Path::new(&args[3]).is_absolute() {
            refuse()
        }
        let Some(parent) = args[2].to_str().and_then(|s| s.parse::<libc::pid_t>().ok()) else {
            refuse()
        };
        let group = own_group();
        verify_sealed(&args[0]);
        let receipt = pipe_fd(&args[4], libc::O_WRONLY);
        let stop = pipe_fd(&args[6], libc::O_RDONLY);
        let ack = pipe_fd(&args[7], libc::O_WRONLY);
        if receipt == stop || receipt == ack || stop == ack {
            refuse();
        }
        let generation = generation(&args[5]);
        guard_parent(parent);
        let (guard, control) = guardian(group, receipt, stop, ack);
        // Fixed original SDK command. Inherited ordinary worker environment
        // is never read, transmitted over IPC or logged by this executor.
        let mut command = Command::new(&args[3]);
        command
            .args(["-B", "-X", "utf8", "-m", "talyx_sdk.process"])
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        unsafe {
            command.pre_exec(move || {
                if libc::signal(libc::SIGTERM, libc::SIG_DFL) == libc::SIG_ERR
                    || libc::signal(libc::SIGUSR1, libc::SIG_DFL) == libc::SIG_ERR
                    || libc::prctl(
                        libc::PR_SET_PDEATHSIG,
                        libc::SIGKILL as libc::c_ulong,
                        0,
                        0,
                        0,
                    ) != 0
                    || libc::getppid() != group
                    || libc::getpgrp() != group
                {
                    return Err(io::Error::from_raw_os_error(libc::EPERM));
                }
                Ok(())
            });
        }
        let child = match command.spawn() {
            Ok(c) => c,
            Err(_) => {
                unsafe { libc::write(control, (&DISARM as *const u8).cast(), 1) };
                let _ = wait_pid(guard, 0);
                refuse()
            }
        };
        let worker = child.id() as libc::pid_t;
        drop(child);
        send_receipt(receipt, generation, parent, group, worker, guard);
        // Fork/spawn complete before starting a control thread.
        let known = [
            identity(parent),
            identity(group),
            identity(worker),
            identity(guard),
        ];
        std::thread::spawn(move || {
            stop_once(stop, ack, generation, parent, group, worker, guard, known)
        });
        let status = loop {
            let Ok((pid, status)) = wait_pid(-1, 0) else {
                fatal_group()
            };
            if pid == guard {
                fatal_group()
            }
            if pid == worker {
                break status;
            }
        };
        // Reap any already-exited adopted children. Never infer absence
        // of live descendants from a racy /proc children snapshot. Keep
        // guardian armed for *every* actual SDK child, even normal exit.
        // It owns the still-live group until the wrapper's true exit
        // closes the private pipe; only its exact group can be killed.
        loop {
            let Ok((pid, _)) = wait_pid(-1, libc::WNOHANG) else {
                fatal_group()
            };
            if pid == guard {
                fatal_group()
            }
            if pid == 0 {
                break;
            }
        }
        // control intentionally stays open until the actual wrapper exit.
        exit_status(status)
    }
}
fn main() {
    #[cfg(target_os = "linux")]
    linux::run();
    #[cfg(not(target_os = "linux"))]
    {
        eprintln!("Native fixture worker launch refused");
        std::process::exit(125);
    }
}
