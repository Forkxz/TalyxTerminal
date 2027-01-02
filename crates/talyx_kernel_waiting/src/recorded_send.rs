//! Explicit recorded-module provisional active phase. Original record/authorization
//! callbacks remain outside Rust; prepared frame cannot enter FIFO until commit.
use super::{
    calls::Calls,
    framing::socket::{FULL, QueuedFrame, SendFact},
    runtime::{NEXT_PLAN, Runtime},
};
use std::{ffi::c_void, slice, sync::atomic::Ordering};
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    ticket: u64,
    origin: u64,
    provider: u64,
    request: u64,
}
pub(super) struct RecordedPlan {
    id: u64,
    key: Key,
    active: Calls,
    queue: [u64; 10],
    frame: Option<QueuedFrame>,
    used: bool,
}
impl RecordedPlan {
    pub(super) fn reservation(&self) -> (u64, u64) {
        self.frame
            .as_ref()
            .map_or((0, 0), |f| (self.key.provider, f.resources()[0]))
    }

    pub(super) fn resources(&self) -> [u64; 4] {
        let frame = self.frame.as_ref().map_or([0; 2], QueuedFrame::resources);
        let a = self.active.resources();
        [frame[0], frame[1], a[0], a[1]]
    }

    pub(super) fn promoted(
        id: u64,
        ticket: u64,
        origin: u64,
        provider: u64,
        request: u64,
        active: Calls,
        queue: [u64; 10],
        frame: QueuedFrame,
    ) -> Self {
        Self {
            id,
            key: Key {
                ticket,
                origin,
                provider,
                request,
            },
            active,
            queue,
            frame: Some(frame),
            used: false,
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_recorded_send_abi() -> u32 {
    1
}
/// Output [status,ticket,origin,provider,request,version]; status1 provisional,
/// 2 active full, 3 FIFO full, 4 aggregate full. Refusal changes neither active nor actual FIFO.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_recorded_send_prepare(
    h: *mut c_void,
    ticket: u64,
    origin: u64,
    provider: u64,
    request: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
    out: *mut u64,
) -> u64 {
    if h.is_null()
        || out.is_null()
        || head.is_null()
        || a == 0
        || a > 1024 * 1024
        || b > 16 * 1024 * 1024
        || (b > 0 && body.is_null())
        || origin == provider
    {
        return 0;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.recorded.is_some()
        || !r.plan.is_null()
        || r.promotion.as_ref().is_some_and(|p| !p.used)
        || !r.registry.ready_module_exact(origin)
        || !r.registry.ready_module_exact(provider)
        || !r.sockets.contains_key(&origin)
    {
        return 0;
    }
    let budget_ok = r.budget_allows(provider, (8 + a + b) as u64);
    let Some(socket) = r.sockets.get_mut(&provider) else {
        return 0;
    };
    let Some(queue) = socket.versioned_snapshot() else {
        return 0;
    };
    let mut active = (*r.calls).clone();
    let result = active.reserve_recorded(ticket, provider, origin, request);
    if result == -2 {
        unsafe { *out.cast::<[u64; 6]>() = [2, ticket, origin, provider, request, queue[9]] };
        return 0;
    }
    if result != 0 {
        return 0;
    }
    if !budget_ok && !socket.frame_full(8 + a + b) {
        unsafe {
            *out.cast::<[u64; 6]>() = [4, ticket, origin, provider, request, queue[9]];
        }
        return 0;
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
        Some(SendFact([1, ticket, origin, provider, request])),
    ) {
        Ok(x) => x,
        Err(x) if x == FULL => {
            unsafe { *out.cast::<[u64; 6]>() = [3, ticket, origin, provider, request, queue[9]] };
            return 0;
        }
        Err(_) => return 0,
    };
    let Ok(id) = NEXT_PLAN.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
    else {
        return 0;
    };
    // Exact original active selector adds provisional row, actual frame
    // remains private and unqueued. All allocation before state publication.
    let plan = RecordedPlan {
        id,
        key: Key {
            ticket,
            origin,
            provider,
            request,
        },
        active: active.clone(),
        queue,
        frame: Some(frame),
        used: false,
    };
    *r.calls = active;
    r.recorded = Some(plan);
    unsafe { *out.cast::<[u64; 6]>() = [1, ticket, origin, provider, request, queue[9]] };
    id
}
/// One attempt; full active state, both ready generations and exact outbound
/// version before changing provisional state and actual FIFO. No pump.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_recorded_send_commit(h: *mut c_void, id: u64, out: *mut u64) -> i32 {
    if h.is_null() || out.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    let Some(p) = r.recorded.as_mut() else {
        return -1;
    };
    if p.id != id || p.used {
        return -1;
    }
    p.used = true;
    let k = p.key;
    if *r.calls != p.active
        || !r.registry.ready_module_exact(k.origin)
        || !r.registry.ready_module_exact(k.provider)
        || !r.sockets.contains_key(&k.origin)
    {
        return -1;
    }
    let Some(socket) = r.sockets.get_mut(&k.provider) else {
        return -1;
    };
    if socket.versioned_snapshot() != Some(p.queue) || p.frame.is_none() {
        return -1;
    }
    if !r
        .calls
        .commit_recorded(k.ticket, k.provider, k.origin, k.request)
    {
        return -1;
    }
    socket.commit_frame(p.frame.take().unwrap());
    unsafe {
        *out.cast::<[u64; 10]>() = socket.versioned_snapshot().expect("exact prepared queue")
    };
    1
}
/// Exact never-queued plan only (including failed commit; no replay). Native
/// retirement may already have removed the provisional row; then just release
/// exact private frame. Hidden prepare id=0 requires full matching key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_recorded_send_abort(
    h: *mut c_void,
    id: u64,
    ticket: u64,
    origin: u64,
    provider: u64,
    request: u64,
) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    let key = Key {
        ticket,
        origin,
        provider,
        request,
    };
    let Some(p) = r.recorded.as_ref() else {
        return if r.calls.recorded_phase(ticket, provider, origin, request) == 0 {
            0
        } else {
            -1
        };
    };
    if (id != 0 && id != p.id) || key != p.key || p.frame.is_none() {
        return -1;
    }
    let removed = r.calls.abort_recorded(ticket, provider, origin, request);
    if removed < 0 {
        return -1;
    }
    r.recorded = None;
    removed
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_recorded_send_free(h: *mut c_void, id: u64) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.recorded
        .as_ref()
        .is_none_or(|p| p.id != id || !p.used || p.frame.is_some())
    {
        return -1;
    }
    r.recorded = None;
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        runtime::*, runtime_send::talyx_runtime_send_versioned_snapshot, runtime_socket::*,
    };
    use std::{
        io::Read,
        net::{TcpListener, TcpStream},
        os::fd::IntoRawFd,
        time::Duration,
    };
    unsafe fn worker(h: *mut c_void) -> (u64, u64, TcpStream) {
        let slot = unsafe { talyx_runtime_registry_apply(h, 1, 0, 0) } as u64;
        let key = unsafe { talyx_runtime_registry_apply(h, 2, slot, 1) } as u64;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        assert_eq!(
            unsafe {
                talyx_runtime_socket_adopt(h, key, listener.accept().unwrap().0.into_raw_fd())
            },
            0
        );
        assert_eq!(unsafe { talyx_runtime_registry_apply(h, 3, key, slot) }, 0);
        (slot, key, peer)
    }
    #[test]
    fn provisional_no_fifo_reply_or_cancel_send_until_exact_commit() {
        unsafe {
            let h = talyx_runtime_new();
            let (os, o, _origin) = worker(h);
            let (_, p, mut peer) = worker(h);
            let head = b"{}";
            let body = b"opaque";
            let prep = |ticket, origin, provider, request, b: &[u8], out: &mut [u64; 6]| {
                talyx_recorded_send_prepare(
                    h,
                    ticket,
                    origin,
                    provider,
                    request,
                    head.as_ptr(),
                    2,
                    b.as_ptr(),
                    b.len(),
                    out.as_mut_ptr(),
                )
            };
            let mut out = [0; 6];
            let mut ack = [0; 10];
            let mut fifo = [0; 10];
            let mut rows = [0; 4096];
            let plan = prep(1, o, p, 10, body, &mut out);
            assert_ne!(plan, 0);
            assert_eq!(out, [1, 1, o, p, 10, 0]);
            assert_eq!(
                talyx_runtime_calls_apply(h, 6, 0, 0, 0, 0, rows.as_mut_ptr(), 4096),
                1
            );
            assert_eq!(rows[0], 3);
            assert_eq!(
                talyx_runtime_calls_apply(h, 2, 1, p, 0, 0, rows.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(
                talyx_runtime_calls_apply(h, 3, 0, 0, o, 10, rows.as_mut_ptr(), 4096),
                1
            );
            assert_eq!(rows[0], 1);
            assert_eq!(
                talyx_runtime_send_versioned_snapshot(h, p, fifo.as_mut_ptr()),
                0
            );
            assert_eq!(fifo, [0; 10]);
            assert_eq!(prep(2, o, p, 11, body, &mut out), 0); // bounded outstanding plan
            assert_eq!(talyx_recorded_send_abort(h, plan, 1, o, 999, 10), -1);
            assert_eq!(talyx_recorded_send_abort(h, plan, 1, o, p, 10), 1);
            assert_eq!(talyx_recorded_send_abort(h, plan, 1, o, p, 10), 0);
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, rows.as_mut_ptr(), 4096),
                0
            );
            let plan = prep(2, o, p, 11, body, &mut out);
            assert_ne!(plan, 0);
            assert_eq!(
                talyx_runtime_socket_enqueue(h, p, head.as_ptr(), 2, body.as_ptr(), body.len()),
                0
            );
            assert_eq!(talyx_runtime_socket_pump(h, p), 0);
            assert_eq!(
                talyx_runtime_send_versioned_snapshot(h, p, fifo.as_mut_ptr()),
                0
            );
            assert_eq!(&fifo[..9], &[0; 9]);
            assert_eq!(fifo[9], 2);
            assert_eq!(talyx_recorded_send_commit(h, plan, ack.as_mut_ptr()), -1); // actual FIFO ABA
            assert_eq!(talyx_recorded_send_abort(h, plan, 2, o, p, 11), 1);
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut raw = [0; 16];
            peer.read_exact(&mut raw).unwrap();
            let plan = prep(3, o, p, 12, body, &mut out);
            assert_ne!(plan, 0);
            assert_eq!(talyx_recorded_send_commit(h, plan, ack.as_mut_ptr()), 1);
            assert_eq!(ack, [16, 16, 1, 1, 3, o, p, 12, 16, 3]);
            assert_eq!(
                talyx_runtime_calls_apply(h, 6, 0, 0, 0, 0, rows.as_mut_ptr(), 4096),
                1
            );
            assert_eq!(rows[0], 6);
            assert_eq!(talyx_recorded_send_abort(h, plan, 3, o, p, 12), -1);
            assert_eq!(talyx_recorded_send_commit(h, plan, ack.as_mut_ptr()), -1);
            assert_eq!(talyx_recorded_send_free(h, plan), 0);
            assert_eq!(talyx_runtime_socket_pump(h, p), 0);
            peer.read_exact(&mut raw).unwrap();
            assert_eq!(&raw[8..], b"{}opaque");
            let plan = prep(4, o, p, 13, body, &mut out);
            assert_ne!(plan, 0);
            assert_eq!(talyx_runtime_registry_apply(h, 5, o, os), 0);
            assert_eq!(
                talyx_runtime_calls_apply(h, 4, 0, 0, o, 0, rows.as_mut_ptr(), 4096),
                2
            );
            assert_eq!(talyx_recorded_send_commit(h, plan, ack.as_mut_ptr()), -1);
            assert_eq!(talyx_recorded_send_abort(h, plan, 4, o, p, 13), 0);
            assert_eq!(talyx_runtime_socket_free(h, o), 0);
            assert_eq!(talyx_runtime_socket_free(h, p), 0);
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn actual_waiting_private_transfer_requires_original_recorded_commit() {
        use crate::promotion::*;
        unsafe {
            let h = talyx_runtime_new();
            let (_, o, _origin) = worker(h);
            let (slot, p, mut peer) = worker(h);
            let mut ws = [0; 1000];
            let mut rows = [0; 4096];
            let mut prepare = [0; 6];
            let mut snap = [0; 10];
            assert_eq!(
                talyx_runtime_waiting_apply(h, 1, 1, slot, o, 1, 1, 20, ws.as_mut_ptr(), 1000),
                0
            );
            let bytes = b"opaque";
            let plan = talyx_runtime_promote_recorded_prepare(
                h,
                1,
                slot,
                o,
                1,
                1,
                20,
                p,
                1,
                2,
                10,
                b"{}".as_ptr(),
                2,
                bytes.as_ptr(),
                bytes.len(),
                prepare.as_mut_ptr(),
            );
            assert_ne!(plan, 0);
            assert_eq!(prepare, [1, 1, 1, 1, p, 0]);
            assert_eq!(
                talyx_runtime_promote_send_commit(h, plan, 11, snap.as_mut_ptr()),
                -1
            );
            assert_eq!(
                talyx_runtime_promote_recorded_commit(h, plan, 11, snap.as_mut_ptr()),
                1
            );
            assert_eq!(snap, [0; 10]);
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), 1000),
                0
            );
            assert_eq!(
                talyx_runtime_calls_apply(h, 6, 0, 0, 0, 0, rows.as_mut_ptr(), 4096),
                1
            );
            assert_eq!(rows[0], 3); // exact provisional active
            assert_eq!(
                talyx_runtime_calls_apply(h, 2, 1, p, 0, 0, rows.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            assert_eq!(
                talyx_runtime_send_versioned_snapshot(h, p, snap.as_mut_ptr()),
                0
            );
            assert_eq!(snap, [0; 10]);
            assert_eq!(talyx_recorded_send_commit(h, plan, snap.as_mut_ptr()), 1);
            assert_eq!(snap, [16, 16, 1, 1, 1, o, p, 2, 16, 1]);
            assert_eq!(talyx_recorded_send_free(h, plan), 0);
            assert_eq!(talyx_runtime_socket_pump(h, p), 0);
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut raw = [0; 16];
            peer.read_exact(&mut raw).unwrap();
            assert_eq!(&raw[8..], b"{}opaque");
            assert_eq!(talyx_runtime_socket_free(h, o), 0);
            assert_eq!(talyx_runtime_socket_free(h, p), 0);
            talyx_runtime_free(h);
        }
    }
}
