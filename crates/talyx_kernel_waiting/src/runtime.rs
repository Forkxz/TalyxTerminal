//! One selected owning Kernel runtime. Existing scalar selectors remain
//! the sole implementation. No endpoint objects, credentials or payloads.
use super::{
    Waiting,
    calls::{Calls, talyx_calls_apply},
    events::{Events, talyx_events_apply},
    registry::{Registry, talyx_registry_apply},
    retirement::{
        Output, rebind_runtime, talyx_retire_commit, talyx_retire_free, talyx_retire_prepare,
    },
    streams::{Streams, talyx_streams_apply},
    talyx_waiting_apply,
};
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::atomic::{AtomicU64, Ordering},
};
pub(super) static NEXT_PLAN: AtomicU64 = AtomicU64::new(1);
#[derive(Default)]
pub(super) struct Runtime {
    pub(super) registry: Box<Registry>,
    pub(super) waiting: Box<Waiting>,
    pub(super) calls: Box<Calls>,
    pub(super) streams: Box<Streams>,
    pub(super) events: Box<Events>,
    pub(super) plan: *mut c_void,
    plan_id: u64,
    plan_mask: u32,
    pub(super) sockets: std::collections::BTreeMap<u64, Box<super::framing::socket::Socket>>,
    pub(super) promotion: Option<super::promotion::Promotion>,
    pub(super) recorded: Option<super::recorded_send::RecordedPlan>,
}
impl Runtime {
    fn handles(&mut self, mask: u32) -> [*mut c_void; 4] {
        let mut handles: [*mut c_void; 4] = [
            (&mut *self.waiting as *mut Waiting).cast(),
            (&mut *self.calls as *mut Calls).cast(),
            (&mut *self.streams as *mut Streams).cast(),
            (&mut *self.events as *mut Events).cast(),
        ];
        for (i, h) in handles.iter_mut().enumerate() {
            if mask & (1 << i) == 0 {
                *h = null_mut();
            }
        }
        handles
    }
    fn free_plan(&mut self) {
        if !self.plan.is_null() {
            unsafe { talyx_retire_free(self.plan) };
            self.plan = null_mut();
            self.plan_mask = 0;
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        self.free_plan();
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_new() -> *mut c_void {
    Box::into_raw(Box::new(Runtime::default())).cast()
}
/// # Safety
/// Private live exact owner handle, original Host owner thread, no active invocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_free(h: *mut c_void) {
    if !h.is_null() {
        unsafe {
            drop(Box::from_raw(h.cast::<Runtime>()));
        }
    }
}
macro_rules! with_runtime {
    ($h:ident,$r:ident,$bad:expr,$body:expr) => {{
        if $h.is_null() {
            return $bad;
        }
        let $r = unsafe { &mut *$h.cast::<Runtime>() };
        $body
    }};
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_waiting_apply(
    h: *mut c_void,
    op: u32,
    ticket: u64,
    provider: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    out: *mut u64,
    capacity: u32,
) -> i32 {
    with_runtime!(h, r, -1, unsafe {
        talyx_waiting_apply(
            (&mut *r.waiting as *mut Waiting).cast(),
            op,
            ticket,
            provider,
            origin,
            request,
            kind,
            deadline,
            out,
            capacity,
        )
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_calls_apply(
    h: *mut c_void,
    op: u32,
    ticket: u64,
    provider: u64,
    origin: u64,
    request: u64,
    out: *mut u64,
    capacity: u32,
) -> i32 {
    with_runtime!(h, r, -1, unsafe {
        talyx_calls_apply(
            (&mut *r.calls as *mut Calls).cast(),
            op,
            ticket,
            provider,
            origin,
            request,
            out,
            capacity,
        )
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_streams_apply(
    h: *mut c_void,
    op: u32,
    ticket: u64,
    provider: u64,
    origin: u64,
    subscription: u64,
    out: *mut u64,
    capacity: u32,
) -> i32 {
    with_runtime!(h, r, -1, unsafe {
        talyx_streams_apply(
            (&mut *r.streams as *mut Streams).cast(),
            op,
            ticket,
            provider,
            origin,
            subscription,
            out,
            capacity,
        )
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_events_apply(
    h: *mut c_void,
    op: u32,
    ticket: u64,
    origin: u64,
    subscription: u64,
    capability: u64,
    out: *mut u64,
    capacity: u32,
) -> i32 {
    with_runtime!(h, r, -1, unsafe {
        talyx_events_apply(
            (&mut *r.events as *mut Events).cast(),
            op,
            ticket,
            origin,
            subscription,
            capability,
            out,
            capacity,
        )
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_registry_apply(
    h: *mut c_void,
    op: u32,
    a: u64,
    b: u64,
) -> i64 {
    with_runtime!(h, r, -1, unsafe {
        talyx_registry_apply((&mut *r.registry as *mut Registry).cast(), op, a, b)
    })
}
/// # Safety
/// Private live owner and distinct writable 4-u64 inventory output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_inventory(h: *mut c_void, out: *mut u64) -> i32 {
    if out.is_null() {
        return -1;
    }
    with_runtime!(h, r, -1, {
        unsafe {
            *out.cast::<[u64; 4]>() = r.registry.inventory();
        }
        0
    })
}
/// Prepare against the runtime's own fields; no external domain handles or plan pointer.
/// Returns one nonzero opaque plan number, 0 on refusal.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retire_prepare(
    h: *mut c_void,
    key: u64,
    slot: u64,
    mask: u32,
    out: *mut Output,
) -> u64 {
    with_runtime!(h, r, 0, {
        if !r.plan.is_null() || r.promotion.as_ref().is_some_and(|p| !p.used) {
            return 0;
        }
        let Ok(next) =
            NEXT_PLAN.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        else {
            return 0;
        };
        let [w, c, s, e] = r.handles(mask);
        let plan = unsafe {
            talyx_retire_prepare(
                (&mut *r.registry as *mut Registry).cast(),
                key,
                slot,
                mask,
                w,
                c,
                s,
                e,
                out,
            )
        };
        if plan.is_null() {
            return 0;
        }
        r.plan = plan;
        r.plan_id = next;
        r.plan_mask = mask;
        next
    })
}
/// Commit only the exact runtime's outstanding plan number: single attempt
/// via original retirement implementation; no cross-handle pairing.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retire_commit(
    h: *mut c_void,
    plan: u64,
    key: u64,
    slot: u64,
    mask: u32,
) -> i32 {
    with_runtime!(h, r, -1, {
        if r.plan.is_null() || plan != r.plan_id {
            return -1;
        }
        let handles = r.handles(r.plan_mask);
        if !unsafe { rebind_runtime(r.plan, &mut *r.registry, handles) } {
            return -1;
        }
        unsafe { talyx_retire_commit(r.plan, key, slot, mask) }
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retire_free(h: *mut c_void, plan: u64) -> i32 {
    with_runtime!(h, r, -1, {
        if r.plan.is_null() || plan != r.plan_id {
            return -1;
        }
        r.free_plan();
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn output() -> Output {
        Output {
            counts: [0; 5],
            waiting_origin: [0; 1000],
            waiting_provider: [0; 1000],
            calls: [0; 4096],
            streams: [0; 4096],
            events: [0; 4096],
        }
    }
    #[test]
    fn single_owner_internal_plan_and_cross_runtime_refusal() {
        unsafe {
            let a = talyx_runtime_new();
            let b = talyx_runtime_new();
            // Same local endpoint numbers in two independent runtimes;
            // plan numbers must never alias across the owning instances.
            let mut plans = Vec::new();
            let mut rows = [0; 4096];
            let mut ws = [0; 1000];
            for r in [a, b] {
                let key = talyx_runtime_registry_apply(r, 2, 0, 2) as u64;
                let peer = talyx_runtime_registry_apply(r, 2, 0, 2) as u64;
                assert_eq!(key, 1);
                assert_eq!(peer, 2);
                let slot = talyx_runtime_registry_apply(r, 1, 0, 0) as u64;
                assert_eq!(
                    talyx_runtime_waiting_apply(
                        r,
                        1,
                        1,
                        slot,
                        key,
                        1,
                        1,
                        10,
                        ws.as_mut_ptr(),
                        1000
                    ),
                    0
                );
                assert_eq!(
                    talyx_runtime_calls_apply(r, 1, 1, peer, key, 1, rows.as_mut_ptr(), 4096),
                    0
                );
                assert_eq!(
                    talyx_runtime_streams_apply(r, 1, 1, peer, key, 1, rows.as_mut_ptr(), 4096),
                    0
                );
                assert_eq!(
                    talyx_runtime_events_apply(r, 1, 1, key, 1, 1, rows.as_mut_ptr(), 4096),
                    0
                );
                assert_eq!(talyx_runtime_registry_apply(r, 5, key, 0), 0);
                let mut out = output();
                let plan = talyx_runtime_retire_prepare(r, key, 0, 15, &mut out);
                assert_ne!(plan, 0);
                assert_eq!(out.counts, [1, 0, 1, 1, 1]);
                assert_eq!(talyx_runtime_retire_prepare(r, key, 0, 15, &mut out), 0);
                plans.push(plan);
            }
            assert_ne!(plans[0], plans[1]);
            assert_eq!(talyx_runtime_retire_commit(b, plans[0], 1, 0, 15), -1);
            assert_eq!(talyx_runtime_retire_free(b, plans[0]), -1);
            assert_eq!(talyx_runtime_retire_commit(a, plans[0], 1, 0, 15), 15);
            assert_eq!(talyx_runtime_retire_commit(a, plans[0], 1, 0, 15), -1);
            assert_eq!(talyx_runtime_retire_free(a, plans[0]), 0);
            assert_eq!(
                talyx_runtime_calls_apply(a, 5, 0, 0, 0, 0, rows.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(
                talyx_runtime_calls_apply(b, 5, 0, 0, 0, 0, rows.as_mut_ptr(), 4096),
                1
            );
            let mut inventory = [0; 4];
            assert_eq!(talyx_runtime_inventory(b, inventory.as_mut_ptr()), 0);
            assert_eq!(inventory, [3, 1, 1, 1]);
            talyx_runtime_free(a);
            talyx_runtime_free(b); // outstanding plan on b drops before all state
        }
    }
}
