//! Private fixture-only stateful restart actor. No worker launch or
//! signal/route authority; only opaque slot/generation and elapsed facts.
#[cfg(target_os = "linux")]
mod linux {
    use std::{
        collections::{HashMap, HashSet},
        env, fs,
        io::{self, Read, Write},
        os::unix::fs::MetadataExt,
        sync::mpsc::{self, RecvTimeoutError},
        thread,
        time::{Duration, Instant},
    };
    const FRAME: usize = 56;
    const MAX_SLOTS: usize = 256;
    const MAX_GENERATIONS: usize = 4096;
    const START: u8 = 1;
    const EXIT: u8 = 2;
    const RETIRE: u8 = 3;
    const STARTED: u8 = 1;
    const WAIT: u8 = 2;
    const DUE: u8 = 3;
    const FAILED: u8 = 4;
    const RETIRED: u8 = 5;
    const REFUSED: u8 = 6;
    type Id = [u8; 16];

    fn refuse() -> ! {
        eprintln!("Native fixture restart controller refused");
        std::process::exit(125)
    }
    fn guard() {
        let args = env::args_os().collect::<Vec<_>>();
        if args.len() != 3 || args[1] != "--fixture-controller" {
            refuse()
        }
        let Some(parent) = args[2].to_str().and_then(|s| s.parse::<libc::pid_t>().ok()) else {
            refuse()
        };
        let own = unsafe { libc::getpid() };
        if parent <= 1
            || unsafe { libc::getppid() } != parent
            || unsafe { libc::getpgrp() } != own
            || unsafe { libc::getsid(0) } != own
        {
            refuse()
        }
        let Some(fd) = args[0]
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
        unsafe {
            libc::close(fd);
            if libc::prctl(
                libc::PR_SET_PDEATHSIG,
                libc::SIGKILL as libc::c_ulong,
                0,
                0,
                0,
            ) != 0
                || libc::getppid() != parent
            {
                refuse()
            }
        }
    }

    #[derive(Copy, Clone, Debug, PartialEq)]
    struct Request {
        op: u8,
        seq: u64,
        slot: Id,
        generation: Id,
        elapsed: f64,
    }
    impl Request {
        fn parse(raw: [u8; FRAME]) -> Option<Self> {
            if &raw[..4] != b"TWRC" || raw[4] != 1 || raw[6..8] != [0, 0] {
                return None;
            }
            let op = raw[5];
            let seq = u64::from_be_bytes(raw[8..16].try_into().ok()?);
            let slot: Id = raw[16..32].try_into().ok()?;
            let generation: Id = raw[32..48].try_into().ok()?;
            let bits = u64::from_be_bytes(raw[48..56].try_into().ok()?);
            let elapsed = f64::from_bits(bits);
            if !matches!(op, START | EXIT | RETIRE)
                || seq == 0
                || slot == [0; 16]
                || generation == [0; 16]
                || (op == EXIT && (!elapsed.is_finite() || elapsed < 0.0))
                || (op != EXIT && bits != 0)
            {
                return None;
            }
            Some(Self {
                op,
                seq,
                slot,
                generation,
                elapsed,
            })
        }
    }
    #[derive(Copy, Clone, Debug, PartialEq)]
    struct Reply {
        request: Request,
        kind: u8,
        failures: u8,
        delay_ms: u32,
    }
    impl Reply {
        fn wire(self) -> [u8; FRAME] {
            let mut raw = [0; FRAME];
            raw[..4].copy_from_slice(b"TWRA");
            raw[4] = 1;
            raw[5] = self.kind;
            raw[8..16].copy_from_slice(&self.request.seq.to_be_bytes());
            raw[16..32].copy_from_slice(&self.request.slot);
            raw[32..48].copy_from_slice(&self.request.generation);
            raw[48] = self.failures;
            raw[52..56].copy_from_slice(&self.delay_ms.to_be_bytes());
            raw
        }
    }
    #[derive(Copy, Clone, Debug)]
    enum Phase {
        Running,
        Waiting {
            request: Request,
            deadline: Instant,
            delay_ms: u32,
        },
        Due,
        Failed,
        Retired,
    }
    struct Record {
        generation: Id,
        failures: u8,
        phase: Phase,
    }
    #[derive(Default)]
    struct Actor {
        seq: u64,
        slots: HashMap<Id, Record>,
        generations: HashSet<Id>,
    }
    impl Actor {
        fn receive(&mut self, request: Request, now: Instant) -> Option<Reply> {
            if self.seq.checked_add(1) != Some(request.seq) {
                return None;
            }
            self.seq = request.seq;
            let mut reply = Reply {
                request,
                kind: REFUSED,
                failures: 0,
                delay_ms: 0,
            };
            match request.op {
                START => {
                    if self.generations.len() >= MAX_GENERATIONS
                        || self.generations.contains(&request.generation)
                    {
                        return Some(reply);
                    }
                    match self.slots.get_mut(&request.slot) {
                        Some(record) if matches!(record.phase, Phase::Due) => {
                            record.generation = request.generation;
                            record.phase = Phase::Running;
                            reply.kind = STARTED;
                            reply.failures = record.failures;
                        }
                        Some(_) => return Some(reply),
                        None => {
                            if self.slots.len() >= MAX_SLOTS {
                                return Some(reply);
                            }
                            self.slots.insert(
                                request.slot,
                                Record {
                                    generation: request.generation,
                                    failures: 0,
                                    phase: Phase::Running,
                                },
                            );
                            reply.kind = STARTED;
                        }
                    }
                    self.generations.insert(request.generation);
                }
                EXIT => {
                    let Some(record) = self.slots.get_mut(&request.slot) else {
                        return Some(reply);
                    };
                    if record.generation != request.generation
                        || !matches!(record.phase, Phase::Running)
                    {
                        return Some(reply);
                    }
                    record.failures = if request.elapsed > 30.0 {
                        0
                    } else {
                        record.failures + 1
                    };
                    reply.failures = record.failures;
                    if record.failures >= 3 {
                        record.phase = Phase::Failed;
                        reply.kind = FAILED;
                    } else {
                        let delay_ms = 200u32 << record.failures;
                        record.phase = Phase::Waiting {
                            request,
                            deadline: now + Duration::from_millis(delay_ms as u64),
                            delay_ms,
                        };
                        reply.kind = WAIT;
                        reply.delay_ms = delay_ms;
                    }
                }
                RETIRE => {
                    let Some(record) = self.slots.get_mut(&request.slot) else {
                        return Some(reply);
                    };
                    if record.generation != request.generation {
                        return Some(reply);
                    }
                    record.phase = Phase::Retired;
                    reply.kind = RETIRED;
                    reply.failures = record.failures;
                }
                _ => return None,
            }
            Some(reply)
        }
        fn deadline(&self) -> Option<Instant> {
            self.slots
                .values()
                .filter_map(|r| match r.phase {
                    Phase::Waiting { deadline, .. } => Some(deadline),
                    _ => None,
                })
                .min()
        }
        fn due(&mut self, now: Instant) -> Vec<Reply> {
            let mut ready = self
                .slots
                .iter_mut()
                .filter_map(|(slot, r)| match r.phase {
                    Phase::Waiting {
                        request,
                        deadline,
                        delay_ms,
                    } if deadline <= now => {
                        r.phase = Phase::Due;
                        Some((
                            deadline,
                            *slot,
                            Reply {
                                request,
                                kind: DUE,
                                failures: r.failures,
                                delay_ms,
                            },
                        ))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            ready.sort_by_key(|(deadline, slot, _)| (*deadline, *slot));
            ready.into_iter().map(|(_, _, reply)| reply).collect()
        }
    }

    enum Input {
        Frame([u8; FRAME]),
        Eof,
        Invalid,
    }
    fn read_inputs(tx: mpsc::SyncSender<Input>) {
        let mut stdin = io::stdin().lock();
        loop {
            let mut raw = [0; FRAME];
            let mut used = 0;
            while used < FRAME {
                match stdin.read(&mut raw[used..]) {
                    Ok(0) => {
                        let _ = tx.send(if used == 0 {
                            Input::Eof
                        } else {
                            Input::Invalid
                        });
                        return;
                    }
                    Ok(n) => used += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => {
                        let _ = tx.send(Input::Invalid);
                        return;
                    }
                }
            }
            if tx.send(Input::Frame(raw)).is_err() {
                return;
            }
        }
    }
    fn emit(out: &mut impl Write, reply: Reply) {
        if out
            .write_all(&reply.wire())
            .and_then(|_| out.flush())
            .is_err()
        {
            refuse()
        }
    }
    pub fn run() {
        guard();
        let (tx, rx) = mpsc::sync_channel(32);
        thread::spawn(move || read_inputs(tx));
        let mut actor = Actor::default();
        let mut out = io::stdout().lock();
        loop {
            // Prefer queued control/cancellation before timer processing.
            let next = match rx.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => {
                    for reply in actor.due(Instant::now()) {
                        emit(&mut out, reply);
                    }
                    match actor.deadline() {
                        Some(deadline) => match rx
                            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        {
                            Ok(value) => Some(value),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => return,
                        },
                        None => match rx.recv() {
                            Ok(value) => Some(value),
                            Err(_) => return,
                        },
                    }
                }
            };
            match next {
                Some(Input::Frame(raw)) => {
                    let Some(request) = Request::parse(raw) else {
                        refuse()
                    };
                    let Some(reply) = actor.receive(request, Instant::now()) else {
                        refuse()
                    };
                    emit(&mut out, reply);
                    // Bounded control queue must not starve other slots'
                    // elapsed timers. A concurrent retire is additionally
                    // fenced by the original Host's wanted/current check.
                    for due in actor.due(Instant::now()) {
                        emit(&mut out, due);
                    }
                }
                Some(Input::Eof) => return,
                Some(Input::Invalid) => refuse(),
                None => {}
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        fn req(seq: u64, op: u8, slot: u8, generation: u8, elapsed: f64) -> Request {
            Request {
                op,
                seq,
                slot: [slot; 16],
                generation: [generation; 16],
                elapsed,
            }
        }
        #[test]
        fn exact_budget_due_and_stable_threshold() {
            let mut a = Actor::default();
            let t = Instant::now();
            assert_eq!(
                a.receive(req(1, START, 1, 1, 0.0), t).unwrap().kind,
                STARTED
            );
            let r = a.receive(req(2, EXIT, 1, 1, 30.0), t).unwrap();
            assert_eq!((r.kind, r.failures, r.delay_ms), (WAIT, 1, 400));
            assert!(a.due(t + Duration::from_millis(399)).is_empty());
            assert_eq!(a.due(t + Duration::from_millis(400))[0].kind, DUE);
            assert_eq!(a.receive(req(3, START, 1, 2, 0.0), t).unwrap().failures, 1);
            let r = a
                .receive(req(4, EXIT, 1, 2, 30.0 + f64::EPSILON * 32.0), t)
                .unwrap();
            assert_eq!((r.kind, r.failures, r.delay_ms), (WAIT, 0, 200));
            assert_eq!(a.due(t + Duration::from_millis(200))[0].kind, DUE);
            for i in 0..3 {
                let seq = 5 + i * 2;
                let generation = 3 + i as u8;
                assert_eq!(
                    a.receive(req(seq, START, 1, generation, 0.0), t)
                        .unwrap()
                        .kind,
                    STARTED
                );
                let r = a
                    .receive(req(seq + 1, EXIT, 1, generation, 0.0), t)
                    .unwrap();
                assert_eq!(r.failures, i as u8 + 1);
                if i < 2 {
                    assert_eq!(r.delay_ms, 400 << i);
                    assert_eq!(
                        a.due(t + Duration::from_millis(r.delay_ms as u64))[0].kind,
                        DUE
                    );
                } else {
                    assert_eq!(r.kind, FAILED);
                    assert!(a.due(t + Duration::from_secs(3)).is_empty());
                }
            }
        }
        #[test]
        fn independent_slots_and_due_order() {
            let t = Instant::now();
            let mut a = Actor::default();
            assert_eq!(
                a.receive(req(1, START, 2, 1, 0.0), t).unwrap().kind,
                STARTED
            );
            assert_eq!(
                a.receive(req(2, START, 1, 2, 0.0), t).unwrap().kind,
                STARTED
            );
            assert_eq!(a.receive(req(3, EXIT, 2, 1, 1.0), t).unwrap().delay_ms, 400);
            assert_eq!(a.receive(req(4, EXIT, 1, 2, 1.0), t).unwrap().delay_ms, 400);
            assert!(a.due(t + Duration::from_millis(399)).is_empty());
            let due = a.due(t + Duration::from_millis(400));
            assert_eq!(
                due.iter().map(|r| r.request.slot[0]).collect::<Vec<_>>(),
                vec![1, 2]
            );
            assert_eq!(
                a.receive(req(5, RETIRE, 1, 2, 0.0), t).unwrap().kind,
                RETIRED
            );
            assert_eq!(
                a.receive(req(6, START, 2, 3, 0.0), t).unwrap().kind,
                STARTED
            );
            assert_eq!(
                a.receive(req(7, START, 1, 4, 0.0), t).unwrap().kind,
                REFUSED
            );
        }
        #[test]
        fn retire_stale_and_replay() {
            let t = Instant::now();
            let mut a = Actor::default();
            assert_eq!(
                a.receive(req(1, START, 1, 1, 0.0), t).unwrap().kind,
                STARTED
            );
            assert_eq!(a.receive(req(2, EXIT, 1, 1, 0.0), t).unwrap().kind, WAIT);
            assert_eq!(
                a.receive(req(3, RETIRE, 1, 2, 0.0), t).unwrap().kind,
                REFUSED
            );
            assert_eq!(
                a.receive(req(4, RETIRE, 1, 1, 0.0), t).unwrap().kind,
                RETIRED
            );
            assert!(a.due(t + Duration::from_secs(1)).is_empty());
            assert_eq!(
                a.receive(req(5, START, 1, 2, 0.0), t).unwrap().kind,
                REFUSED
            );
            assert_eq!(
                a.receive(req(6, START, 2, 1, 0.0), t).unwrap().kind,
                REFUSED
            );
            assert_eq!(
                a.receive(req(7, START, 2, 2, 0.0), t).unwrap().kind,
                STARTED
            );
            assert!(a.receive(req(7, EXIT, 2, 2, 0.0), t).is_none());
        }
    }
}
fn main() {
    #[cfg(target_os = "linux")]
    linux::run();
    #[cfg(not(target_os = "linux"))]
    std::process::exit(125);
}
