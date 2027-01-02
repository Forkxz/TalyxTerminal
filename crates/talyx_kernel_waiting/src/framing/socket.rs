//! Selected Linux socket owner. Python selector observes readiness, never reads or writes this fd.
use super::*;
use std::{
    collections::VecDeque,
    ffi::c_void,
    io::{ErrorKind, Read, Write},
    net::TcpStream,
    os::fd::FromRawFd,
};
const QUEUE: usize = 32 * 1024 * 1024;
const FRAMES: usize = 4096;
const EOF: i32 = -4;
const IO: i32 = -5;
pub(crate) const FULL: i32 = -6;
pub(crate) const AGGREGATE_FULL: i32 = -7;
/// Opaque admission metadata retained only with its actual queued bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SendFact(pub(crate) [u64; 5]);
pub(crate) struct QueuedFrame {
    raw: Vec<u8>,
    fact: Option<SendFact>,
}
impl QueuedFrame {
    /// Exact wire length and Vec capacity; excludes allocator overhead.
    pub(crate) fn resources(&self) -> [u64; 2] {
        [self.raw.len() as u64, self.raw.capacity() as u64]
    }
}
pub(crate) struct Socket {
    tcp: TcpStream,
    decoder: Decoder,
    queue: VecDeque<QueuedFrame>,
    offset: usize,
    allocated: usize,
    pending: usize,
    poison: i32,
    generation: u64,
    send_version: u64,
}
impl Socket {
    pub(crate) fn allocated_wire(&self) -> u64 {
        self.allocated as u64
    }
    pub(crate) fn frame_full(&self, n: usize) -> bool {
        self.allocated.checked_add(n).is_none_or(|v| v > QUEUE) || self.queue.len() >= FRAMES
    }

    /// Passive diagnostic, never peeks/drains/changes poison or generation.
    /// pending, allocated wire, frames, raw capacity, descriptor capacity,
    /// decoder pending, decoder len, decoder capacity, poisoned.
    pub(crate) fn decoder_resources(&self) -> [u64; 3] {
        [
            self.decoder.pending() as u64,
            self.decoder.buf.len() as u64,
            self.decoder.buf.capacity() as u64,
        ]
    }
    pub(crate) fn resources(&self) -> [u64; 9] {
        let [pending, len, capacity] = self.decoder_resources();
        [
            self.pending as u64,
            self.allocated as u64,
            self.queue.len() as u64,
            self.queue.iter().map(|f| f.resources()[1]).sum(),
            (self.queue.capacity() * std::mem::size_of::<QueuedFrame>()) as u64,
            pending,
            len,
            capacity,
            u64::from(self.poison != 0),
        ]
    }

    fn fail(&mut self, code: i32) -> i32 {
        self.poison = code;
        self.send_version = self.send_version.saturating_add(1);
        self.queue.clear();
        self.offset = 0;
        self.allocated = 0;
        self.pending = 0;
        code
    }
    fn recv(&mut self) -> i32 {
        self.recv_bounded(None)
    }
    pub(crate) fn decoder_capacity(&self) -> u64 {
        self.decoder.buf.capacity() as u64
    }
    pub(crate) fn release_empty_decoder(&mut self, headroom: usize) {
        // No copy/eviction: only after all bytes of complete frames consumed.
        if self.decoder.pending() == 0 && self.decoder.buf.capacity() > headroom {
            self.decoder.buf = Vec::new();
            self.decoder.offset = 0;
        }
    }
    pub(crate) fn recv_bounded(&mut self, limit: Option<usize>) -> i32 {
        if self.poison != 0 {
            return self.poison;
        }
        match self.decoder.peek() {
            Ok(None) => {}
            Ok(Some(_)) => return BAD,
            Err(x) => return self.fail(x),
        }
        let mut buf = [0; CHUNK];
        match self.tcp.read(&mut buf) {
            Ok(0) => {
                let x = self.decoder.finish();
                self.fail(if x == 0 { EOF } else { x })
            }
            Ok(n) => {
                let x = if let Some(cap) = limit {
                    self.decoder.feed_bounded(&buf[..n], Some(cap))
                } else {
                    self.decoder.feed(&buf[..n])
                };
                if x != 0 { self.fail(x) } else { n as i32 }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => 0,
            Err(_) => self.fail(IO),
        }
    }
    /// Nonmutating logical preflight: capacity reservation and exact encode
    /// before changing either active ledger or the FIFO.
    pub(crate) fn prepare_frame(
        &mut self,
        h: &[u8],
        b: &[u8],
        fact: Option<SendFact>,
    ) -> Result<QueuedFrame, i32> {
        if self.poison != 0 {
            return Err(self.poison);
        }
        if self.send_version == u64::MAX {
            return Err(BAD);
        }
        let n = HEADER + h.len() + b.len();
        if self.frame_full(n) {
            return Err(FULL);
        }
        let mut raw = Vec::new();
        if raw.try_reserve_exact(n).is_err() || self.queue.try_reserve(1).is_err() {
            return Err(BAD);
        }
        raw.resize(n, 0);
        let x = encode(h, b, &mut raw);
        if x != 0 {
            return Err(x);
        }
        Ok(QueuedFrame { raw, fact })
    }
    /// Reserved, no fallible allocation, no pump/callback.
    pub(crate) fn commit_frame(&mut self, frame: QueuedFrame) {
        self.pending += frame.raw.len();
        self.allocated += frame.raw.len();
        self.queue.push_back(frame);
        self.send_version += 1;
    }
    pub(crate) fn send_snapshot(&self) -> Option<[u64; 9]> {
        if self.poison != 0 {
            return None;
        }
        let mut out = [0; 9];
        out[0] = self.pending as u64;
        out[1] = self.allocated as u64;
        out[2] = self.queue.len() as u64;
        if let Some(row) = self.queue.back() {
            if let Some(fact) = row.fact {
                out[3..8].copy_from_slice(&fact.0);
            }
            out[8] = row.raw.len() as u64;
        }
        Some(out)
    }
    pub(crate) fn versioned_snapshot(&self) -> Option<[u64; 10]> {
        let queue = self.send_snapshot()?;
        let mut out = [0; 10];
        out[..9].copy_from_slice(&queue);
        out[9] = self.send_version;
        Some(out)
    }
    fn enqueue(&mut self, h: &[u8], b: &[u8]) -> i32 {
        match self.prepare_frame(h, b, None) {
            Ok(frame) => {
                self.commit_frame(frame);
                0
            }
            Err(x) => self.fail(x),
        }
    }
    fn pump(&mut self) -> i32 {
        if self.poison != 0 {
            return self.poison;
        }
        let mut budget = 4 * CHUNK;
        while budget > 0 {
            let Some(front) = self.queue.front() else {
                return 0;
            };
            if self.send_version == u64::MAX {
                return self.fail(BAD);
            }
            let end = (self.offset + budget).min(front.raw.len());
            match self.tcp.write(&front.raw[self.offset..end]) {
                Ok(0) => return self.fail(IO),
                Ok(n) => {
                    self.send_version += 1;
                    budget -= n;
                    self.offset += n;
                    self.pending -= n;
                    if self.offset == front.raw.len() {
                        self.allocated -= front.raw.len();
                        self.queue.pop_front();
                        self.offset = 0;
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    break;
                }
                Err(_) => return self.fail(IO),
            }
        }
        0
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_socket_abi() -> u32 {
    1
}
/// Takes ownership unconditionally of one valid detached fd, even on refusal.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_adopt(fd: i32) -> *mut c_void {
    unsafe { Socket::adopt(fd) }.map_or(std::ptr::null_mut(), |s| Box::into_raw(Box::new(s)).cast())
}
impl Socket {
    /// Consumes exactly one detached fd, including on refusal.
    pub(crate) unsafe fn adopt(fd: i32) -> Option<Self> {
        if fd < 0 {
            return None;
        }
        let tcp = unsafe { TcpStream::from_raw_fd(fd) };
        if tcp.set_nonblocking(true).is_err()
            || tcp.local_addr().map_or(true, |a| !a.ip().is_loopback())
            || tcp.peer_addr().map_or(true, |a| !a.ip().is_loopback())
        {
            return None;
        }
        Some(Self {
            tcp,
            decoder: Decoder::default(),
            queue: VecDeque::new(),
            offset: 0,
            allocated: 0,
            pending: 0,
            poison: 0,
            generation: 0,
            send_version: 0,
        })
    }
}

macro_rules! sock {
    ($h:ident,$s:ident,$e:expr) => {{
        if $h.is_null() {
            return BAD;
        }
        catch_unwind(AssertUnwindSafe(|| {
            let $s = unsafe { &mut *$h.cast::<Socket>() };
            $e
        }))
        .unwrap_or(BAD)
    }};
}
/// Bind the original registry's monotonic authenticated endpoint generation once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_bind_generation(h: *mut c_void, g: u64) -> i32 {
    sock!(h, s, {
        if g == 0 || g > 65536 || s.generation != 0 || s.poison != 0 {
            return BAD;
        }
        s.generation = g;
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_generation(h: *mut c_void) -> i32 {
    sock!(h, s, s.generation as i32)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_recv(h: *mut c_void) -> i32 {
    sock!(h, s, s.recv())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_peek(h: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return BAD;
    }
    sock!(h, s, {
        if s.poison != 0 {
            return s.poison;
        }
        match s.decoder.peek() {
            Ok(Some((a, b))) => {
                unsafe {
                    *out = a as u32;
                    *out.add(1) = b as u32;
                }
                1
            }
            Ok(None) => 0,
            Err(x) => s.fail(x),
        }
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_take(h: *mut c_void, out: *mut u8, n: usize) -> i32 {
    if out.is_null() || n == 0 || n > HEAD + BODY {
        return BAD;
    }
    sock!(h, s, {
        if s.poison != 0 {
            return s.poison;
        }
        s.decoder.take(unsafe { slice::from_raw_parts_mut(out, n) })
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_enqueue(
    h: *mut c_void,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
) -> i32 {
    if head.is_null() || a == 0 || a > HEAD || b > BODY || (b > 0 && body.is_null()) {
        return BAD;
    }
    sock!(
        h,
        s,
        s.enqueue(
            unsafe { slice::from_raw_parts(head, a) },
            if b == 0 {
                &[]
            } else {
                unsafe { slice::from_raw_parts(body, b) }
            }
        )
    )
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_pump(h: *mut c_void) -> i32 {
    sock!(h, s, s.pump())
}
/// Returns exact inbound pending and outbound pending/allocated counts, not payload.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_counts(h: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return BAD;
    }
    sock!(h, s, {
        if s.poison != 0 {
            return s.poison;
        }
        unsafe {
            *out = s.decoder.pending() as u32;
            *out.add(1) = s.pending as u32;
            *out.add(2) = s.allocated as u32;
        }
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_socket_free(h: *mut c_void) {
    if !h.is_null() {
        unsafe {
            drop(Box::from_raw(h.cast::<Socket>()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Duration;
    fn pair() -> (Socket, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (tcp, _) = listener.accept().unwrap();
        tcp.set_nonblocking(true).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        (
            Socket {
                tcp,
                decoder: Decoder::default(),
                queue: VecDeque::new(),
                offset: 0,
                allocated: 0,
                pending: 0,
                poison: 0,
                generation: 0,
                send_version: 0,
            },
            peer,
        )
    }
    #[test]
    fn native_fifo_and_receive_opaque() {
        let (mut s, mut peer) = pair();
        assert_eq!(s.enqueue(b"{}", b"abc"), 0);
        assert_eq!(s.enqueue(b"{ }", b"def"), 0);
        assert_eq!(s.pump(), 0);
        assert_eq!(s.pending, 0);
        assert_eq!(s.allocated, 0);
        let mut a = [0; 27];
        peer.read_exact(&mut a).unwrap();
        assert_eq!(&a[..8], &[2, 0, 0, 0, 3, 0, 0, 0]);
        assert_eq!(&a[8..13], b"{}abc");
        assert_eq!(&a[13..21], &[3, 0, 0, 0, 3, 0, 0, 0]);
        assert_eq!(&a[21..], b"{ }def");
        peer.write_all(&a).unwrap();
        for _ in 0..100 {
            if s.recv() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(s.decoder.peek(), Ok(Some((2, 3))));
        let mut first = [0; 5];
        assert_eq!(s.decoder.take(&mut first), 0);
        assert_eq!(&first, b"{}abc");
        assert_eq!(s.decoder.peek(), Ok(Some((3, 3))));
    }
    #[test]
    fn bounded_frame_and_byte_admission_poison() {
        let (mut s, _) = pair();
        for _ in 0..FRAMES {
            assert_eq!(s.enqueue(b"{}", b""), 0);
        }
        assert_eq!(s.enqueue(b"{}", b""), FULL);
        assert_eq!(s.pump(), FULL);
        assert_eq!(s.pending, 0);
        let (mut s, _) = pair();
        let body = vec![0; BODY];
        assert_eq!(s.enqueue(b"{}", &body), 0);
        assert_eq!(s.enqueue(b"{}", &body), FULL);
        assert_eq!(s.pending, 0);
        assert_eq!(s.allocated, 0);
    }
}
