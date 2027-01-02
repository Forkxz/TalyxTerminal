//! Selected direct-send barrier. Existing ledger selectors and exact encoded
//! FIFO are the sole implementations. No original authorization here.
use super::{
    framing::socket::{FULL, SendFact},
    runtime::Runtime,
};
use std::{ffi::c_void, slice};
const HEAD: usize = 1024 * 1024;
const BODY: usize = 16 * 1024 * 1024;
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_send_abi() -> u32 {
    1
}

/// Same owner-thread invocation, exact registered current module and origin.
/// 1 committed, 2 active capacity, 3 duplicate, 4 FIFO capacity, 5 aggregate capacity, -1 refused.
/// On every noncommit return logical state is unchanged. No socket pump.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_send(
    h: *mut c_void,
    kind: u64,
    ticket: u64,
    origin: u64,
    provider: u64,
    request: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
    out: *mut u64,
) -> i32 {
    unsafe {
        send(
            h, kind, ticket, origin, provider, request, head, a, body, b, out, false,
        )
    }
}
/// Exact selected ready module origin, using identical admission/encode/FIFO.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_read_send(
    h: *mut c_void,
    kind: u64,
    ticket: u64,
    origin: u64,
    provider: u64,
    request: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
    out: *mut u64,
) -> i32 {
    unsafe {
        send(
            h, kind, ticket, origin, provider, request, head, a, body, b, out, true,
        )
    }
}
unsafe fn send(
    h: *mut c_void,
    kind: u64,
    ticket: u64,
    origin: u64,
    provider: u64,
    request: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
    out: *mut u64,
    module_read: bool,
) -> i32 {
    if h.is_null()
        || out.is_null()
        || head.is_null()
        || a == 0
        || a > HEAD
        || b > BODY
        || (b > 0 && body.is_null())
        || !matches!(kind, 1 | 2)
    {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if !r.registry.active_exact(origin) || !r.registry.ready_module_exact(provider) {
        return -1;
    }
    if module_read
        && (origin == provider
            || !r.registry.ready_module_exact(origin)
            || !r.sockets.contains_key(&origin))
    {
        return -1;
    }
    let budget_ok = r.budget_allows(provider, (8 + a + b) as u64);
    let Some(socket) = r.sockets.get_mut(&provider) else {
        return -1;
    };
    // Existing selectors operate on a private candidate, never publish if
    // actual frame cannot be admitted. One owner thread, no reentrant callback.
    let mut next_call = None;
    let mut next_stream = None;
    let admitted = if kind == 1 {
        let mut next = (*r.calls).clone();
        let x = next.promote_existing(ticket, provider, origin, request);
        next_call = Some(next);
        x
    } else {
        let mut next = (*r.streams).clone();
        let x = next.promote_existing(ticket, provider, origin, request);
        next_stream = Some(next);
        x
    };
    match admitted {
        0 => {}
        -2 => return 2,
        -3 if kind == 2 => return 3,
        _ => return -1,
    }
    if !budget_ok && !socket.frame_full(8 + a + b) {
        return 5;
    }
    let head = unsafe { slice::from_raw_parts(head, a) };
    let body = if b == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(body, b) }
    };
    let frame = match socket.prepare_frame(
        head,
        body,
        Some(SendFact([kind, ticket, origin, provider, request])),
    ) {
        Ok(frame) => frame,
        Err(x) if x == FULL => return 4,
        Err(_) => return -1,
    };
    // Keep ledger boxed addresses invariant for existing retirement plans.
    // No allocation/callback/IO between these two assignments.
    if let Some(next) = next_call {
        *r.calls = next
    }
    if let Some(next) = next_stream {
        *r.streams = next
    }
    socket.commit_frame(frame);
    unsafe {
        *out.cast::<[u64; 9]>() = socket.send_snapshot().expect("prepared unpoisoned socket")
    };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_send_snapshot(
    h: *mut c_void,
    key: u64,
    out: *mut u64,
) -> i32 {
    if h.is_null() || out.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if !r.registry.ready_module_exact(key) {
        return -1;
    }
    let Some(snapshot) = r.sockets.get(&key).and_then(|s| s.send_snapshot()) else {
        return -1;
    };
    unsafe { *out.cast::<[u64; 9]>() = snapshot };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_send_versioned_snapshot(
    h: *mut c_void,
    key: u64,
    out: *mut u64,
) -> i32 {
    if h.is_null() || out.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if !r.registry.ready_module_exact(key) {
        return -1;
    }
    let Some(snapshot) = r.sockets.get(&key).and_then(|s| s.versioned_snapshot()) else {
        return -1;
    };
    unsafe { *out.cast::<[u64; 10]>() = snapshot };
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        runtime::{
            talyx_runtime_calls_apply, talyx_runtime_free, talyx_runtime_new,
            talyx_runtime_registry_apply, talyx_runtime_streams_apply,
        },
        runtime_socket::{
            talyx_runtime_socket_adopt, talyx_runtime_socket_free, talyx_runtime_socket_pump,
        },
    };
    use std::{
        io::Read,
        net::{TcpListener, TcpStream},
        os::fd::IntoRawFd,
        time::Duration,
    };
    #[test]
    fn actual_fifo_and_ledger_commit_no_pump_duplicate_stale_and_full() {
        unsafe {
            let h = talyx_runtime_new();
            let slot = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
            let p = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            let o = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let fd = listener.accept().unwrap().0.into_raw_fd();
            assert_eq!(talyx_runtime_socket_adopt(h, p, fd), 0);
            let mut ack = [0; 9];
            let mut snap = [0; 9];
            let mut ledger = [0; 4096];
            let head = b"{}";
            let body = b"opaque";
            let send = |k, t, origin, request, b: &[u8], out: &mut [u64; 9]| {
                talyx_runtime_send(
                    h,
                    k,
                    t,
                    origin,
                    p,
                    request,
                    head.as_ptr(),
                    head.len(),
                    b.as_ptr(),
                    b.len(),
                    out.as_mut_ptr(),
                )
            };
            assert_eq!(send(1, 1, o, 1, body, &mut ack), -1); // pending provider
            assert_eq!(talyx_runtime_registry_apply(h, 3, p, slot), 0);
            assert_eq!(send(1, 1, o, 1, body, &mut ack), 1);
            assert_eq!(ack, [16, 16, 1, 1, 1, o, p, 1, 16]);
            assert_eq!(talyx_runtime_send_snapshot(h, p, snap.as_mut_ptr()), 0);
            assert_eq!(snap, ack);
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, ledger.as_mut_ptr(), 4096),
                1
            );
            assert_eq!(ledger[0], 1);
            peer.set_nonblocking(true).unwrap();
            assert_eq!(
                peer.read(&mut [0; 32]).unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            assert_eq!(send(1, 1, o, 1, body, &mut ack), -1); // replay
            assert_eq!(send(2, 1, o, 3, body, &mut ack), 1);
            assert_eq!(send(2, 2, o, 3, body, &mut ack), 3); // duplicate
            assert_eq!(send(1, 2, 65536, 7, body, &mut ack), -1);
            assert_eq!(
                talyx_runtime_streams_apply(h, 6, 0, 0, 0, 0, ledger.as_mut_ptr(), 4096),
                1
            );
            assert_eq!(ledger[0], 1);
            assert_eq!(talyx_runtime_socket_pump(h, p), 0);
            peer.set_nonblocking(false).unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut actual = [0; 32];
            peer.read_exact(&mut actual).unwrap();
            assert_eq!(&actual[..8], &[2, 0, 0, 0, 6, 0, 0, 0]);
            assert_eq!(&actual[8..16], b"{}opaque");
            assert_eq!(&actual[..16], &actual[16..]);
            assert_eq!(talyx_runtime_send_snapshot(h, p, snap.as_mut_ptr()), 0);
            assert_eq!(snap, [0; 9]);
            let large = vec![7; BODY];
            assert_eq!(send(1, 2, o, 2, &large, &mut ack), 1);
            let accepted = ack;
            // New prequeue overflow refuses only candidate, doesn't discard
            // previous already accepted bytes or append active ticket.
            assert_eq!(send(1, 3, o, 3, &large, &mut ack), 4);
            assert_eq!(talyx_runtime_send_snapshot(h, p, snap.as_mut_ptr()), 0);
            assert_eq!(snap, accepted);
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, ledger.as_mut_ptr(), 4096),
                2
            );
            assert_eq!(&ledger[..2], &[1, 2]);
            assert_eq!(talyx_runtime_registry_apply(h, 5, p, slot), 0);
            assert_eq!(send(1, 3, o, 3, body, &mut ack), -1);
            assert_eq!(talyx_runtime_socket_free(h, p), 0);
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn read_origin_requires_exact_ready_owned_module_and_distinct_mode() {
        use crate::{promotion::*, runtime::talyx_runtime_waiting_apply};
        unsafe {
            let h = talyx_runtime_new();
            let ps = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
            let os = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
            let p = talyx_runtime_registry_apply(h, 2, ps, 1) as u64;
            let o = talyx_runtime_registry_apply(h, 2, os, 1) as u64;
            let window = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let adopt = |key| {
                let l = TcpListener::bind("127.0.0.1:0").unwrap();
                let peer = TcpStream::connect(l.local_addr().unwrap()).unwrap();
                assert_eq!(
                    talyx_runtime_socket_adopt(h, key, l.accept().unwrap().0.into_raw_fd()),
                    0
                );
                peer
            };
            let mut peer = adopt(p);
            assert_eq!(talyx_runtime_registry_apply(h, 3, p, ps), 0);
            let bytes = b"opaque";
            let mut ack = [0; 9];
            let mut snap = [0; 10];
            let send = |origin, provider, ticket, out: &mut [u64; 9]| {
                talyx_runtime_read_send(
                    h,
                    1,
                    ticket,
                    origin,
                    provider,
                    ticket,
                    b"{}".as_ptr(),
                    2,
                    bytes.as_ptr(),
                    bytes.len(),
                    out.as_mut_ptr(),
                )
            };
            assert_eq!(send(o, p, 1, &mut ack), -1); // pending origin
            assert_eq!(send(window, p, 1, &mut ack), -1);
            let _origin = adopt(o);
            assert_eq!(send(o, p, 1, &mut ack), -1); // adopted but not ready
            assert_eq!(talyx_runtime_registry_apply(h, 3, o, os), 0);
            assert_eq!(send(o, o, 1, &mut ack), -1); // self
            assert_eq!(send(o, p, 1, &mut ack), 1);
            assert_eq!(ack, [16, 16, 1, 1, 1, o, p, 1, 16]);
            assert_eq!(talyx_runtime_socket_pump(h, p), 0);
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut raw = [0; 16];
            peer.read_exact(&mut raw).unwrap();
            assert_eq!(&raw[8..], b"{}opaque");
            let mut ws = [0; 1000];
            let mut po = [0; 6];
            assert_eq!(
                talyx_runtime_waiting_apply(h, 1, 1, ps, o, 1, 2, 20, ws.as_mut_ptr(), 1000),
                0
            );
            let plan = talyx_runtime_promote_read_prepare(
                h,
                1,
                ps,
                o,
                1,
                2,
                20,
                p,
                2,
                2,
                10,
                b"{}".as_ptr(),
                2,
                bytes.as_ptr(),
                bytes.len(),
                po.as_mut_ptr(),
            );
            assert_ne!(plan, 0);
            assert_eq!(po, [1, 1, 2, 2, p, 2]);
            assert_eq!(
                talyx_runtime_promote_send_commit(h, plan, 11, snap.as_mut_ptr()),
                -1
            );
            assert_eq!(
                talyx_runtime_promote_recorded_commit(h, plan, 11, snap.as_mut_ptr()),
                -1
            );
            assert_eq!(
                talyx_runtime_promote_read_commit(h, plan, 11, snap.as_mut_ptr()),
                1
            );
            assert_eq!(snap, [16, 16, 1, 2, 2, o, p, 2, 16, 3]);
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            assert_eq!(talyx_runtime_socket_pump(h, p), 0);
            peer.read_exact(&mut raw).unwrap();
            assert_eq!(&raw[8..], b"{}opaque");
            assert_eq!(talyx_runtime_registry_apply(h, 5, o, os), 0);
            assert_eq!(send(o, p, 3, &mut ack), -1);
            assert_eq!(talyx_runtime_socket_free(h, o), 0);
            assert_eq!(talyx_runtime_socket_free(h, p), 0);
            talyx_runtime_free(h);
        }
    }
}
