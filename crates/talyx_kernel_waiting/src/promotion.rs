//! Atomic waiting-to-active promotion, using existing selectors, inside
//! one exact owning Runtime. No request bodies or callback authority.
use super::{
    Fact, Waiting,
    calls::Calls,
    framing::socket::{FULL as FIFO_FULL, QueuedFrame, SendFact},
    recorded_send::RecordedPlan,
    runtime::{NEXT_PLAN, Runtime},
    streams::Streams,
};
use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    slice,
    sync::atomic::Ordering,
};
const W: usize = 1000;
const ADMIT: u64 = 1;
const FULL: u64 = 2;
const DUPLICATE: u64 = 3;
const EXPIRED: u64 = 4;
const QUEUE_FULL: u64 = 5;
const AGGREGATE_FULL: u64 = 6;
struct SendPlan {
    before: [u64; 10],
    frame: Option<QueuedFrame>,
}
enum Target {
    Call(Calls, Calls),
    Stream(Streams, Streams),
}
pub(super) struct Promotion {
    id: u64,
    row: Fact,
    provider: u64,
    status: u64,
    waiting: (Waiting, Waiting),
    target: Target,
    send: Option<SendPlan>,
    recorded: bool,
    module_read: bool,
    active_ticket: u64,
    active_request: u64,
    pub(super) used: bool,
}
impl Promotion {
    pub(super) fn reservation(&self) -> (u64, u64) {
        self.send
            .as_ref()
            .and_then(|s| s.frame.as_ref())
            .map_or((0, 0), |f| (self.provider, f.resources()[0]))
    }

    /// Private staged frame length/capacity and actual cloned ledger rows/capacity bytes.
    pub(super) fn resources(&self) -> [u64; 4] {
        let frame = self
            .send
            .as_ref()
            .and_then(|s| s.frame.as_ref())
            .map_or([0; 2], QueuedFrame::resources);
        let w = [self.waiting.0.resources(), self.waiting.1.resources()];
        let a = match &self.target {
            Target::Call(a, b) => [a.resources(), b.resources()],
            Target::Stream(a, b) => [a.resources(), b.resources()],
        };
        [
            frame[0],
            frame[1],
            w.iter().chain(a.iter()).map(|x| x[0]).sum(),
            w.iter().chain(a.iter()).map(|x| x[1]).sum(),
        ]
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_promotion_abi() -> u32 {
    1
}
/// Read-only original FIFO provider selector on a clone; exact current ready owner.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_preview(
    h: *mut c_void,
    slot: u64,
    provider: u64,
    out: *mut u64,
    cap: u32,
) -> i32 {
    if h.is_null() || out.is_null() || cap as usize != W {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let r = unsafe { &mut *h.cast::<Runtime>() };
        if !r.registry.ready_exact(slot, provider) {
            return -1;
        }
        let mut copy = (*r.waiting).clone();
        copy.apply(
            2,
            Fact {
                ticket: 0,
                provider: slot,
                origin: 0,
                request: 0,
                kind: 0,
                deadline: 0,
                charge: [0; 3],
            },
            unsafe { &mut *out.cast::<[u64; W]>() },
        )
    }))
    .unwrap_or(-1)
}
/// Prepare exactly the first currently waiting slot record. Existing add
/// selector determines target admission. Explicit FULL/DUPLICATE/EXPIRED
/// plans remove waiting only, never write or dispatch a target record.
/// Output [status,waiting ticket,active ticket (0 refusal),kind,provider].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_prepare(
    h: *mut c_void,
    ticket: u64,
    slot: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    provider: u64,
    active_ticket: u64,
    active_request: u64,
    now: u64,
    out: *mut u64,
) -> u64 {
    unsafe {
        prepare(
            h,
            ticket,
            slot,
            origin,
            request,
            kind,
            deadline,
            provider,
            active_ticket,
            active_request,
            now,
            out,
            None,
            false,
            false,
        )
    }
}
/// Selected waiting+active+actual FIFO plan. Output original five fields plus
/// exact outbound version; frame retained privately until commit/free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_send_prepare(
    h: *mut c_void,
    ticket: u64,
    slot: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    provider: u64,
    active_ticket: u64,
    active_request: u64,
    now: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
    out: *mut u64,
) -> u64 {
    unsafe {
        frame_prepare(
            h,
            ticket,
            slot,
            origin,
            request,
            kind,
            deadline,
            provider,
            active_ticket,
            active_request,
            now,
            head,
            a,
            body,
            b,
            out,
            false,
            false,
        )
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_recorded_prepare(
    h: *mut c_void,
    ticket: u64,
    slot: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    provider: u64,
    active_ticket: u64,
    active_request: u64,
    now: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
    out: *mut u64,
) -> u64 {
    unsafe {
        frame_prepare(
            h,
            ticket,
            slot,
            origin,
            request,
            kind,
            deadline,
            provider,
            active_ticket,
            active_request,
            now,
            head,
            a,
            body,
            b,
            out,
            true,
            false,
        )
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_read_prepare(
    h: *mut c_void,
    ticket: u64,
    slot: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    provider: u64,
    active_ticket: u64,
    active_request: u64,
    now: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
    out: *mut u64,
) -> u64 {
    unsafe {
        frame_prepare(
            h,
            ticket,
            slot,
            origin,
            request,
            kind,
            deadline,
            provider,
            active_ticket,
            active_request,
            now,
            head,
            a,
            body,
            b,
            out,
            false,
            true,
        )
    }
}
unsafe fn frame_prepare(
    h: *mut c_void,
    ticket: u64,
    slot: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    provider: u64,
    active_ticket: u64,
    active_request: u64,
    now: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
    out: *mut u64,
    recorded: bool,
    module_read: bool,
) -> u64 {
    if head.is_null()
        || a == 0
        || a > 1024 * 1024
        || b > 16 * 1024 * 1024
        || (b > 0 && body.is_null())
    {
        return 0;
    }
    let head = unsafe { slice::from_raw_parts(head, a) };
    let body = if b == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(body, b) }
    };
    unsafe {
        prepare(
            h,
            ticket,
            slot,
            origin,
            request,
            kind,
            deadline,
            provider,
            active_ticket,
            active_request,
            now,
            out,
            Some((head, body)),
            recorded,
            module_read,
        )
    }
}
unsafe fn prepare(
    h: *mut c_void,
    ticket: u64,
    slot: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    provider: u64,
    active_ticket: u64,
    active_request: u64,
    now: u64,
    out: *mut u64,
    frame: Option<(&[u8], &[u8])>,
    recorded: bool,
    module_read: bool,
) -> u64 {
    if h.is_null()
        || out.is_null()
        || ticket == 0
        || active_ticket == 0
        || active_request == 0
        || now == 0
        || deadline == 0
        || !matches!(kind, 1 | 2)
    {
        return 0;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let r = unsafe { &mut *h.cast::<Runtime>() };
        if r.promotion.is_some()
            || !r.plan.is_null()
            || !r.registry.ready_exact(slot, provider)
            || !r.registry.active_exact(origin)
        {
            return 0;
        }
        if recorded
            && (kind != 1
                || origin == provider
                || r.recorded.is_some()
                || !r.registry.ready_module_exact(origin)
                || !r.sockets.contains_key(&origin))
        {
            return 0;
        }
        if module_read
            && (recorded
                || origin == provider
                || !r.registry.ready_module_exact(origin)
                || !r.sockets.contains_key(&origin))
        {
            return 0;
        }
        let row = Fact {
            ticket,
            provider: slot,
            origin,
            request,
            kind,
            deadline,
            charge: [0; 3],
        };
        let Some(full_row) = r.waiting.rows.iter().find(|x| x.provider == slot) else {
            return 0;
        };
        if !full_row.same_identity(&row) {
            return 0;
        }
        let row = *full_row;
        let old = (*r.waiting).clone();
        let mut next = old.clone();
        let mut wout = [0; W];
        if next.apply(6, row, &mut wout) != 1 || wout[0] != ticket {
            return 0;
        }
        let expired = now >= deadline;
        let (code, mut target) = if kind == 1 {
            let before = (*r.calls).clone();
            let mut after = before.clone();
            let code = if expired {
                0
            } else {
                if recorded {
                    after.reserve_recorded(active_ticket, provider, origin, active_request)
                } else {
                    after.promote_existing(active_ticket, provider, origin, active_request)
                }
            };
            (code, Target::Call(before, after))
        } else {
            let before = (*r.streams).clone();
            let mut after = before.clone();
            let code = if expired {
                0
            } else {
                after.promote_existing(active_ticket, provider, origin, active_request)
            };
            (code, Target::Stream(before, after))
        };
        let mut status = if expired {
            EXPIRED
        } else {
            match code {
                0 => ADMIT,
                -2 => FULL,
                -3 if kind == 2 => DUPLICATE,
                _ => return 0,
            }
        };
        let send = if let Some((head, body)) = frame {
            if !r.registry.ready_module_exact(provider) {
                return 0;
            }
            let budget_ok = r.budget_allows(provider, (8 + head.len() + body.len()) as u64);
            let Some(socket) = r.sockets.get_mut(&provider) else {
                return 0;
            };
            let Some(before) = socket.versioned_snapshot() else {
                return 0;
            };
            let prepared =
                if status == ADMIT && !socket.frame_full(8 + head.len() + body.len()) && !budget_ok
                {
                    status = AGGREGATE_FULL;
                    match &mut target {
                        Target::Call(before, after) => *after = before.clone(),
                        Target::Stream(before, after) => *after = before.clone(),
                    }
                    None
                } else if status == ADMIT {
                    match socket.prepare_frame(
                        head,
                        body,
                        Some(SendFact([
                            kind,
                            active_ticket,
                            origin,
                            provider,
                            active_request,
                        ])),
                    ) {
                        Ok(frame) => Some(frame),
                        Err(x) if x == FIFO_FULL => {
                            status = QUEUE_FULL;
                            // Target must be unchanged on waiting-only refusal.
                            match &mut target {
                                Target::Call(before, after) => *after = before.clone(),
                                Target::Stream(before, after) => *after = before.clone(),
                            }
                            None
                        }
                        Err(_) => return 0,
                    }
                } else {
                    None
                };
            Some(SendPlan {
                before,
                frame: prepared,
            })
        } else {
            None
        };
        let Ok(id) =
            NEXT_PLAN.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        else {
            return 0;
        };
        unsafe {
            *out.cast::<[u64; 5]>() = [
                status,
                ticket,
                if status == ADMIT { active_ticket } else { 0 },
                kind,
                provider,
            ];
        }
        if let Some(s) = send.as_ref() {
            unsafe {
                *out.add(5) = s.before[9];
            }
        }
        r.promotion = Some(Promotion {
            id,
            row,
            provider,
            status,
            waiting: (old, next),
            target,
            send,
            recorded,
            module_read,
            active_ticket,
            active_request,
            used: false,
        });
        id
    }))
    .unwrap_or(0)
}
/// One attempt; exact full pre-state and live original generation, fresh
/// monotonic deadline check before any swap. Status ACK as above.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_commit(h: *mut c_void, id: u64, now: u64) -> i32 {
    unsafe { commit(h, id, now, std::ptr::null_mut(), false, false) }
}
/// Commit versioned FIFO plan once, exact original waiting/active and
/// outbound FIFO version+state. Output exact post FIFO snapshot, no pump.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_send_commit(
    h: *mut c_void,
    id: u64,
    now: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    unsafe { commit(h, id, now, out, false, false) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_recorded_commit(
    h: *mut c_void,
    id: u64,
    now: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    unsafe { commit(h, id, now, out, true, false) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_read_commit(
    h: *mut c_void,
    id: u64,
    now: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    unsafe { commit(h, id, now, out, false, true) }
}
unsafe fn commit(
    h: *mut c_void,
    id: u64,
    now: u64,
    out: *mut u64,
    recorded: bool,
    module_read: bool,
) -> i32 {
    if h.is_null() || now == 0 {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let r = unsafe { &mut *h.cast::<Runtime>() };
        let Some(p) = r.promotion.as_mut() else {
            return -1;
        };
        if p.id != id
            || p.used
            || p.recorded != recorded
            || p.module_read != module_read
            || p.send.is_some() != !out.is_null()
        {
            return -1;
        }
        p.used = true;
        if !r.registry.ready_exact(p.row.provider, p.provider)
            || !r.registry.active_exact(p.row.origin)
            || (*r.waiting) != p.waiting.0
            || (now >= p.row.deadline) != (p.status == EXPIRED)
        {
            return -1;
        }
        if recorded
            && (r.recorded.is_some()
                || !r.registry.ready_module_exact(p.row.origin)
                || !r.sockets.contains_key(&p.row.origin))
        {
            return -1;
        }
        if module_read
            && (p.row.origin == p.provider
                || !r.registry.ready_module_exact(p.row.origin)
                || !r.sockets.contains_key(&p.row.origin))
        {
            return -1;
        }
        match &p.target {
            Target::Call(before, _) if *r.calls != *before => return -1,
            Target::Stream(before, _) if *r.streams != *before => return -1,
            _ => {}
        }
        // Exact snapshot and mutation version: enqueue+complete pump may
        // return to same counts/tail, but never same generation version.
        let socket = if let Some(send) = p.send.as_ref() {
            if !r.registry.ready_module_exact(p.provider) {
                return -1;
            }
            let Some(socket) = r.sockets.get_mut(&p.provider) else {
                return -1;
            };
            if socket.versioned_snapshot() != Some(send.before)
                || send.frame.is_some() != (p.status == ADMIT)
            {
                return -1;
            }
            Some(socket)
        } else {
            None
        };
        // A recorded promotion publishes only the provisional active row and
        // the private Stage80 plan. It cannot enqueue bytes or pump.
        let pending = if recorded && p.status == ADMIT {
            let Target::Call(_, after) = &p.target else {
                return -1;
            };
            let send = p.send.as_mut().unwrap();
            Some(RecordedPlan::promoted(
                p.id,
                p.active_ticket,
                p.row.origin,
                p.provider,
                p.active_request,
                after.clone(),
                send.before,
                send.frame.take().expect("prepared private frame"),
            ))
        } else {
            None
        };
        // All three writes are reserved/no callback/no pump.
        *r.waiting = std::mem::take(&mut p.waiting.1);
        match &mut p.target {
            Target::Call(_, after) => *r.calls = std::mem::take(after),
            Target::Stream(_, after) => *r.streams = std::mem::take(after),
        }
        if recorded {
            r.recorded = pending;
        }
        if let Some(socket) = socket {
            if let Some(frame) = p.send.as_mut().unwrap().frame.take() {
                socket.commit_frame(frame)
            }
            unsafe {
                *out.cast::<[u64; 10]>() =
                    socket.versioned_snapshot().expect("exact prepared socket")
            };
        }
        p.status as i32
    }))
    .unwrap_or(-1)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_free(h: *mut c_void, id: u64) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.promotion.as_ref().is_none_or(|p| p.id != id) {
        return -1;
    }
    r.promotion = None;
    0
}

/// Abandon only an exact, never-committed waiting plan when its returned
/// identifier is unavailable. No ledger mutation and no committed replay.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_promote_abort(
    h: *mut c_void,
    ticket: u64,
    slot: u64,
    origin: u64,
    provider: u64,
    kind: u64,
) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    match r.promotion.as_ref() {
        None => 0,
        Some(p)
            if !p.used
                && p.row.ticket == ticket
                && p.row.provider == slot
                && p.row.origin == origin
                && p.provider == provider
                && p.row.kind == kind =>
        {
            r.promotion = None;
            0
        }
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::*;
    unsafe fn fixture() -> (*mut c_void, u64, u64, u64) {
        let h = talyx_runtime_new();
        let slot = unsafe { talyx_runtime_registry_apply(h, 1, 0, 0) } as u64;
        let provider = unsafe { talyx_runtime_registry_apply(h, 2, slot, 1) } as u64;
        let origin = unsafe { talyx_runtime_registry_apply(h, 2, 0, 2) } as u64;
        assert_eq!(
            unsafe { talyx_runtime_registry_apply(h, 3, provider, slot) },
            0
        );
        (h, slot, provider, origin)
    }
    unsafe fn queue(h: *mut c_void, slot: u64, origin: u64, ticket: u64, kind: u64, deadline: u64) {
        let mut out = [0; W];
        assert_eq!(
            unsafe {
                talyx_runtime_waiting_apply(
                    h,
                    1,
                    ticket,
                    slot,
                    origin,
                    ticket,
                    kind,
                    deadline,
                    out.as_mut_ptr(),
                    W as u32,
                )
            },
            0
        );
    }
    #[test]
    fn fifo_wrong_owner_cancel_and_deadline_before_commit() {
        unsafe {
            let (h, slot, provider, origin) = fixture();
            let mut out = [0; 5];
            let mut ws = [0; W];
            let mut active = [0; 4096];
            queue(h, slot, origin, 1, 1, 20);
            queue(h, slot, origin, 2, 2, 30);
            assert_eq!(
                talyx_runtime_promote_preview(h, slot, origin, ws.as_mut_ptr(), W as u32),
                -1
            );
            assert_eq!(
                talyx_runtime_promote_preview(h, slot, provider, ws.as_mut_ptr(), W as u32),
                2
            );
            assert_eq!(&ws[..2], &[1, 2]);
            assert_eq!(
                talyx_runtime_promote_prepare(
                    h,
                    2,
                    slot,
                    origin,
                    2,
                    2,
                    30,
                    provider,
                    1,
                    1,
                    10,
                    out.as_mut_ptr()
                ),
                0
            );
            assert_eq!(
                talyx_runtime_promote_prepare(
                    h,
                    1,
                    slot,
                    origin,
                    1,
                    1,
                    20,
                    origin,
                    1,
                    1,
                    10,
                    out.as_mut_ptr()
                ),
                0
            );
            let id = talyx_runtime_promote_prepare(
                h,
                1,
                slot,
                origin,
                1,
                1,
                20,
                provider,
                1,
                1,
                10,
                out.as_mut_ptr(),
            );
            assert_ne!(id, 0);
            assert_eq!(out, [ADMIT, 1, 1, 1, provider]);
            assert_eq!(talyx_runtime_promote_commit(h, id, 20), -1);
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                2
            );
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(talyx_runtime_promote_free(h, id), 0);
            let expired = talyx_runtime_promote_prepare(
                h,
                1,
                slot,
                origin,
                1,
                1,
                20,
                provider,
                2,
                1,
                20,
                out.as_mut_ptr(),
            );
            assert_ne!(expired, 0);
            assert_eq!(out, [EXPIRED, 1, 0, 1, provider]);
            assert_eq!(talyx_runtime_promote_commit(h, expired, 20), 4);
            assert_eq!(talyx_runtime_promote_free(h, expired), 0);
            let canceled = talyx_runtime_promote_prepare(
                h,
                2,
                slot,
                origin,
                2,
                2,
                30,
                provider,
                1,
                1,
                21,
                out.as_mut_ptr(),
            );
            assert_ne!(canceled, 0);
            assert_eq!(
                talyx_runtime_waiting_apply(
                    h,
                    6,
                    2,
                    slot,
                    origin,
                    2,
                    2,
                    30,
                    ws.as_mut_ptr(),
                    W as u32
                ),
                1
            );
            assert_eq!(talyx_runtime_promote_commit(h, canceled, 22), -1);
            assert_eq!(
                talyx_runtime_streams_apply(h, 6, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(talyx_runtime_promote_free(h, canceled), 0);
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn capacity_duplicate_and_exact_unused_abort() {
        unsafe {
            let (h, slot, provider, origin) = fixture();
            let mut out = [0; 5];
            let mut active = [0; 4096];
            let mut ws = [0; W];
            for ticket in 1..=4096 {
                assert_eq!(
                    talyx_runtime_calls_apply(
                        h,
                        1,
                        ticket,
                        provider,
                        origin,
                        ticket,
                        active.as_mut_ptr(),
                        4096
                    ),
                    0
                );
            }
            queue(h, slot, origin, 1, 1, 100);
            let full = talyx_runtime_promote_prepare(
                h,
                1,
                slot,
                origin,
                1,
                1,
                100,
                provider,
                4097,
                4097,
                1,
                out.as_mut_ptr(),
            );
            assert_ne!(full, 0);
            assert_eq!(out, [FULL, 1, 0, 1, provider]);
            assert_eq!(talyx_runtime_promote_commit(h, full, 2), 2);
            assert_eq!(talyx_runtime_promote_free(h, full), 0);
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                4096
            );
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                0
            );
            assert_eq!(
                talyx_runtime_streams_apply(
                    h,
                    1,
                    1,
                    provider,
                    origin,
                    700,
                    active.as_mut_ptr(),
                    4096
                ),
                0
            );
            queue(h, slot, origin, 2, 2, 100);
            let dup = talyx_runtime_promote_prepare(
                h,
                2,
                slot,
                origin,
                2,
                2,
                100,
                provider,
                2,
                700,
                3,
                out.as_mut_ptr(),
            );
            assert_ne!(dup, 0);
            assert_eq!(out, [DUPLICATE, 2, 0, 2, provider]);
            assert_eq!(
                talyx_runtime_promote_abort(h, 2, slot, origin, origin, 2),
                -1
            );
            assert_eq!(
                talyx_runtime_promote_abort(h, 2, slot, origin, provider, 2),
                0
            );
            assert_eq!(talyx_runtime_promote_commit(h, dup, 3), -1);
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                1
            );
            let dup = talyx_runtime_promote_prepare(
                h,
                2,
                slot,
                origin,
                2,
                2,
                100,
                provider,
                3,
                700,
                4,
                out.as_mut_ptr(),
            );
            assert_eq!(talyx_runtime_promote_commit(h, dup, 5), 3);
            assert_eq!(talyx_runtime_promote_free(h, dup), 0);
            assert_eq!(
                talyx_runtime_streams_apply(h, 6, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                1
            );
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn exact_generation_and_full_active_version_before_pair_swap() {
        unsafe {
            let (h, slot, provider, origin) = fixture();
            let mut out = [0; 5];
            let mut active = [0; 4096];
            let mut ws = [0; W];
            queue(h, slot, origin, 1, 1, 100);
            let plan = talyx_runtime_promote_prepare(
                h,
                1,
                slot,
                origin,
                1,
                1,
                100,
                provider,
                1,
                1,
                1,
                out.as_mut_ptr(),
            );
            assert_ne!(plan, 0);
            // Existing active state changes including high-water ABA; no pair swap.
            assert_eq!(
                talyx_runtime_calls_apply(h, 1, 2, provider, origin, 2, active.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(
                talyx_runtime_calls_apply(h, 2, 2, provider, 0, 0, active.as_mut_ptr(), 4096),
                1
            );
            assert_eq!(talyx_runtime_promote_commit(h, plan, 2), -1);
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                1
            );
            let plan = talyx_runtime_promote_prepare(
                h,
                1,
                slot,
                origin,
                1,
                1,
                100,
                provider,
                3,
                3,
                2,
                out.as_mut_ptr(),
            );
            assert_ne!(plan, 0);
            assert_eq!(talyx_runtime_registry_apply(h, 5, provider, slot), 0);
            assert_eq!(talyx_runtime_promote_commit(h, plan, 3), -1);
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            let fresh = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            assert_eq!(talyx_runtime_registry_apply(h, 3, fresh, slot), 0);
            let plan = talyx_runtime_promote_prepare(
                h,
                1,
                slot,
                origin,
                1,
                1,
                100,
                fresh,
                3,
                3,
                3,
                out.as_mut_ptr(),
            );
            assert_ne!(plan, 0);
            assert_eq!(talyx_runtime_promote_commit(h, plan, 4), 1);
            assert_eq!(talyx_runtime_promote_commit(h, plan, 4), -1);
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                0
            );
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                1
            );
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn actual_three_state_fifo_aba_expiry_and_waiting_only_full() {
        use crate::{
            runtime_send::talyx_runtime_send_versioned_snapshot,
            runtime_socket::{
                talyx_runtime_socket_adopt, talyx_runtime_socket_enqueue,
                talyx_runtime_socket_free, talyx_runtime_socket_pump,
            },
        };
        use std::{
            io::Read,
            net::{TcpListener, TcpStream},
            os::fd::IntoRawFd,
            time::Duration,
        };
        unsafe {
            let h = talyx_runtime_new();
            let slot = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
            let p = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            let o = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut peer = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            assert_eq!(
                talyx_runtime_socket_adopt(h, p, l.accept().unwrap().0.into_raw_fd()),
                0
            );
            assert_eq!(talyx_runtime_registry_apply(h, 3, p, slot), 0);
            let head = b"{}";
            let body = b"opaque";
            let prep = |ticket, kind, deadline, now, b: &[u8], out: &mut [u64; 6]| {
                talyx_runtime_promote_send_prepare(
                    h,
                    ticket,
                    slot,
                    o,
                    ticket,
                    kind,
                    deadline,
                    p,
                    ticket,
                    ticket,
                    now,
                    head.as_ptr(),
                    2,
                    b.as_ptr(),
                    b.len(),
                    out.as_mut_ptr(),
                )
            };
            let mut po = [0; 6];
            let mut ack = [0; 10];
            let mut snap = [0; 10];
            let mut ws = [0; W];
            let mut active = [0; 4096];
            queue(h, slot, o, 1, 1, 20);
            let plan = prep(1, 1, 20, 10, body, &mut po);
            assert_ne!(plan, 0);
            assert_eq!(po, [1, 1, 1, 1, p, 0]);
            // Pending plan has no active entry, actual FIFO bytes or pumping.
            assert_eq!(
                talyx_runtime_send_versioned_snapshot(h, p, snap.as_mut_ptr()),
                0
            );
            assert_eq!(snap, [0; 10]);
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                0
            );
            // Real enqueue + complete pump: identical queue counts/tail,
            // exact version advanced, old plan cannot commit.
            assert_eq!(
                talyx_runtime_socket_enqueue(h, p, head.as_ptr(), 2, body.as_ptr(), body.len()),
                0
            );
            assert_eq!(talyx_runtime_socket_pump(h, p), 0);
            assert_eq!(
                talyx_runtime_send_versioned_snapshot(h, p, snap.as_mut_ptr()),
                0
            );
            assert_eq!(&snap[..9], &[0; 9]);
            assert_eq!(snap[9], 2);
            assert_eq!(
                talyx_runtime_promote_send_commit(h, plan, 11, ack.as_mut_ptr()),
                -1
            );
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                1
            );
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut raw = [0; 16];
            peer.read_exact(&mut raw).unwrap();
            // Original pair-only commit cannot consume the three-state plan.
            let plan = prep(1, 1, 20, 11, body, &mut po);
            assert_ne!(plan, 0);
            assert_eq!(talyx_runtime_promote_commit(h, plan, 12), -1);
            assert_eq!(
                talyx_runtime_promote_send_commit(h, plan, 20, ack.as_mut_ptr()),
                -1
            );
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            let plan = prep(1, 1, 20, 11, body, &mut po);
            assert_ne!(plan, 0);
            assert_eq!(
                talyx_runtime_promote_send_commit(h, plan, 12, ack.as_mut_ptr()),
                1
            );
            assert_eq!(ack, [16, 16, 1, 1, 1, o, p, 1, 16, 3]);
            assert_eq!(
                talyx_runtime_promote_send_commit(h, plan, 12, ack.as_mut_ptr()),
                -1
            );
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                0
            );
            assert_eq!(
                talyx_runtime_calls_apply(h, 5, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                1
            );
            let large = vec![9; 16 * 1024 * 1024];
            assert_eq!(
                talyx_runtime_socket_enqueue(h, p, head.as_ptr(), 2, large.as_ptr(), large.len()),
                0
            );
            assert_eq!(
                talyx_runtime_send_versioned_snapshot(h, p, snap.as_mut_ptr()),
                0
            );
            let before = snap;
            queue(h, slot, o, 2, 2, 30);
            let plan = prep(2, 2, 30, 12, &large, &mut po);
            assert_ne!(plan, 0);
            assert_eq!(po, [5, 2, 0, 2, p, before[9]]);
            assert_eq!(
                talyx_runtime_promote_send_commit(h, plan, 13, ack.as_mut_ptr()),
                5
            );
            assert_eq!(ack, before);
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            assert_eq!(
                talyx_runtime_waiting_apply(h, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                0
            );
            assert_eq!(
                talyx_runtime_streams_apply(h, 6, 0, 0, 0, 0, active.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(
                talyx_runtime_send_versioned_snapshot(h, p, snap.as_mut_ptr()),
                0
            );
            assert_eq!(snap, before);
            assert_eq!(talyx_runtime_socket_free(h, p), 0);
            talyx_runtime_free(h);
        }
    }
}
