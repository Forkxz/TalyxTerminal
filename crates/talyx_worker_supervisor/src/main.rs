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
    fn guardian(group: libc::pid_t) -> (libc::pid_t, libc::c_int) {
        let mut pipe = [-1; 2];
        if unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            refuse()
        }
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            unsafe {
                libc::close(pipe[1]);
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
        if args.len() != 4 || args[1] != "--fixture-worker" || !Path::new(&args[3]).is_absolute() {
            refuse()
        }
        let Some(parent) = args[2].to_str().and_then(|s| s.parse::<libc::pid_t>().ok()) else {
            refuse()
        };
        let group = own_group();
        verify_sealed(&args[0]);
        guard_parent(parent);
        let (guard, control) = guardian(group);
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
