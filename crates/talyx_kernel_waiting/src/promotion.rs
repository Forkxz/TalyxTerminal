//! Atomic waiting-to-active promotion, using existing selectors, inside
//! one exact owning Runtime. No request bodies or callback authority.
use super::{
    Fact, Waiting,
    calls::Calls,
    runtime::{NEXT_PLAN, Runtime},
    streams::Streams,
};
use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::Ordering,
};
const W: usize = 1000;
const ADMIT: u64 = 1;
const FULL: u64 = 2;
const DUPLICATE: u64 = 3;
const EXPIRED: u64 = 4;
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
    pub(super) used: bool,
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
        let row = Fact {
            ticket,
            provider: slot,
            origin,
            request,
            kind,
            deadline,
        };
        if r.waiting.rows.iter().find(|x| x.provider == slot) != Some(&row) {
            return 0;
        }
        let old = (*r.waiting).clone();
        let mut next = old.clone();
        let mut wout = [0; W];
        if next.apply(6, row, &mut wout) != 1 || wout[0] != ticket {
            return 0;
        }
        let expired = now >= deadline;
        let (code, target) = if kind == 1 {
            let before = (*r.calls).clone();
            let mut after = before.clone();
            let code = if expired {
                0
            } else {
                after.promote_existing(active_ticket, provider, origin, active_request)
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
        let status = if expired {
            EXPIRED
        } else {
            match code {
                0 => ADMIT,
                -2 => FULL,
                -3 if kind == 2 => DUPLICATE,
                _ => return 0,
            }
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
        r.promotion = Some(Promotion {
            id,
            row,
            provider,
            status,
            waiting: (old, next),
            target,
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
    if h.is_null() || now == 0 {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let r = unsafe { &mut *h.cast::<Runtime>() };
        let Some(p) = r.promotion.as_mut() else {
            return -1;
        };
        if p.id != id || p.used {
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
        match &p.target {
            Target::Call(before, _) if *r.calls != *before => return -1,
            Target::Stream(before, _) if *r.streams != *before => return -1,
            _ => {}
        }
        // No fallible allocation or callbacks during exact pair swap.
        let after = std::mem::take(&mut p.waiting.1);
        *r.waiting = after;
        match &mut p.target {
            Target::Call(_, after) => *r.calls = std::mem::take(after),
            Target::Stream(_, after) => *r.streams = std::mem::take(after),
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
}
