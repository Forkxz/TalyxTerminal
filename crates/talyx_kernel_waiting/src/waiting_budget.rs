//! Explicit selected waiting resource ownership; only exact trusted lengths,
//! no private bodies, cursors, user identities or Python object pointers.
use super::{Fact, LIMIT, WaitingBudget, runtime::Runtime};
use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
};
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_waiting_budget_abi() -> u32 {
    1
}
/// Configure once before any original authenticated registry allocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_waiting_budget_configure(
    h: *mut c_void,
    limit: u64,
    origin: u64,
    ticket: u64,
) -> i32 {
    if h.is_null() || ticket == 0 || ticket > origin || origin > limit {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.waiting.budget.is_some()
        || r.registry.inventory()[0] != 0
        || r.waiting.high != 0
        || !r.waiting.rows.is_empty()
    {
        return -1;
    }
    r.waiting.budget = Some(WaitingBudget {
        limit,
        per_origin: origin,
        per_ticket: ticket,
    });
    0
}
/// Atomic selected actual insertion; no separate charge transaction. Old
/// uncharged add is disallowed by Waiting when budget is configured.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_waiting_budget_admit(
    h: *mut c_void,
    ticket: u64,
    provider: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    body: u64,
    cursor: u64,
    cursor_copy: u64,
) -> i32 {
    if h.is_null()
        || body > 16 * 1024 * 1024
        || cursor > 1024 * 1024
        || cursor_copy > 1024 * 1024
        || cursor_copy > cursor
        || (kind == 1 && (cursor != 0 || cursor_copy != 0))
    {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let r = unsafe { &mut *h.cast::<Runtime>() };
        if !r.registry.active_exact(origin) || !r.registry.slot_known(provider) {
            return -1;
        }
        r.waiting.admit(
            Fact {
                ticket,
                provider,
                origin,
                request,
                kind,
                deadline,
                charge: [body, cursor, cursor_copy],
            },
            true,
        )
    }))
    .unwrap_or(-1)
}
/// Exact live ordered fields [limit,per_origin,per_ticket,body,cursor,copy,count],
/// followed by [ticket,origin,body,cursor,copy] per actual waiting row.
/// Capacity fixed, no partial publish on failure, no callback/dispatch.
const FIELDS: usize = 7 + LIMIT * 5;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_waiting_budget_snapshot(
    h: *mut c_void,
    out: *mut u64,
    n: usize,
) -> i32 {
    if h.is_null() || out.is_null() || n != FIELDS {
        return -1;
    }
    let r = unsafe { &*h.cast::<Runtime>() };
    let Some(b) = r.waiting.budget else {
        return -1;
    };
    let mut v = [0u64; FIELDS];
    v[0] = b.limit;
    v[1] = b.per_origin;
    v[2] = b.per_ticket;
    v[6] = r.waiting.rows.len() as u64;
    for (i, row) in r.waiting.rows.iter().enumerate() {
        for j in 0..3 {
            let Some(total) = v[3 + j].checked_add(row.charge[j]) else {
                return -1;
            };
            v[3 + j] = total;
        }
        let pos = 7 + i * 5;
        v[pos] = row.ticket;
        v[pos + 1] = row.origin;
        v[pos + 2..pos + 5].copy_from_slice(&row.charge);
    }
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) };
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promotion::{
        talyx_runtime_promote_commit, talyx_runtime_promote_free, talyx_runtime_promote_prepare,
    };
    use crate::runtime::{
        talyx_runtime_free, talyx_runtime_new, talyx_runtime_registry_apply,
        talyx_runtime_waiting_apply,
    };
    #[test]
    fn exact_charges_count_reject_cancel_and_promotion() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_waiting_budget_configure(h, 100, 60, 50), 0);
            assert_eq!(talyx_runtime_waiting_budget_configure(h, 100, 60, 50), -1);
            let slot = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
            let origin = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let peer = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let target = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            assert_eq!(talyx_runtime_registry_apply(h, 3, target, slot), 0);
            let mut rows = [0u64; LIMIT];
            // Old uncharged add cannot bypass actual budget (even zero body).
            assert_eq!(
                talyx_runtime_waiting_apply(
                    h,
                    1,
                    1,
                    slot,
                    origin,
                    1,
                    1,
                    100,
                    rows.as_mut_ptr(),
                    LIMIT as u32
                ),
                -1
            );
            assert_eq!(
                talyx_runtime_waiting_budget_admit(h, 1, slot, origin, 1, 2, 100, 20, 10, 10),
                0
            );
            assert_eq!(
                talyx_runtime_waiting_budget_admit(h, 2, slot, origin, 2, 1, 100, 21, 0, 0),
                -3
            );
            assert_eq!(
                talyx_runtime_waiting_budget_admit(h, 3, slot, peer, 3, 1, 100, 51, 0, 0),
                -3
            );
            assert_eq!(
                talyx_runtime_waiting_budget_admit(h, 4, slot, peer, 4, 1, 100, 50, 0, 0),
                0
            );
            assert_eq!(
                talyx_runtime_waiting_budget_admit(h, 5, slot, origin, 5, 1, 100, 11, 0, 0),
                -3
            );
            let mut snap = [0u64; FIELDS];
            assert_eq!(
                talyx_runtime_waiting_budget_snapshot(h, snap.as_mut_ptr(), FIELDS - 1),
                -1
            );
            assert_eq!(
                talyx_runtime_waiting_budget_snapshot(h, snap.as_mut_ptr(), FIELDS),
                0
            );
            assert_eq!(
                &snap[..17],
                &[
                    100, 60, 50, 70, 10, 10, 2, 1, origin, 20, 10, 10, 4, peer, 50, 0, 0
                ]
            );
            assert_eq!(
                talyx_runtime_waiting_apply(
                    h,
                    3,
                    0,
                    0,
                    origin,
                    1,
                    2,
                    0,
                    rows.as_mut_ptr(),
                    LIMIT as u32
                ),
                1
            );
            assert_eq!(rows[0], 1);
            assert_eq!(
                talyx_runtime_waiting_budget_snapshot(h, snap.as_mut_ptr(), FIELDS),
                0
            );
            assert_eq!(&snap[..12], &[100, 60, 50, 50, 0, 0, 1, 4, peer, 50, 0, 0]);
            assert_eq!(
                talyx_runtime_waiting_budget_admit(h, 6, slot, origin, 6, 1, 100, 40, 0, 0),
                0
            );
            // Existing exact promotion clones full state, no separate charge commit.
            let mut plan_out = [0u64; 5];
            let p = talyx_runtime_promote_prepare(
                h,
                4,
                slot,
                peer,
                4,
                1,
                100,
                target,
                1,
                1,
                10,
                plan_out.as_mut_ptr(),
            );
            assert_ne!(p, 0);
            assert_eq!(talyx_runtime_promote_commit(h, p, 11), 1);
            assert_eq!(talyx_runtime_promote_free(h, p), 0);
            assert_eq!(
                talyx_runtime_waiting_budget_snapshot(h, snap.as_mut_ptr(), FIELDS),
                0
            );
            assert_eq!(
                &snap[..12],
                &[100, 60, 50, 40, 0, 0, 1, 6, origin, 40, 0, 0]
            );
            assert_eq!(talyx_runtime_registry_apply(h, 5, origin, 0), 0);
            assert_eq!(
                talyx_runtime_waiting_budget_admit(h, 7, slot, origin, 7, 1, 100, 1, 0, 0),
                -1
            );
            assert_eq!(
                talyx_runtime_waiting_apply(
                    h,
                    4,
                    6,
                    0,
                    0,
                    0,
                    0,
                    100,
                    rows.as_mut_ptr(),
                    LIMIT as u32
                ),
                1
            );
            assert_eq!(
                talyx_runtime_waiting_budget_snapshot(h, snap.as_mut_ptr(), FIELDS),
                0
            );
            assert_eq!(&snap[..7], &[100, 60, 50, 0, 0, 0, 0]);
            talyx_runtime_free(h);
        }
    }
}
