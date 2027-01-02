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
    pub(super) budget: Option<super::budget::Budget>,
    pub(super) receive_budget: Option<super::receive_budget::ReceiveBudget>,
    pub(super) registry: Box<Registry>,
    pub(super) waiting: Box<Waiting>,
    pub(super) calls: Box<Calls>,
    pub(super) streams: Box<Streams>,
    pub(super) events: Box<Events>,
    pub(super) plan: *mut c_void,
    pub(super) retirement_receipt: Option<super::retirement_receipt::ReceiptFence>,
    pub(super) retirement_lifecycle: Option<super::retirement_lifecycle::LifecycleFence>,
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
    with_runtime!(h, r, -1, {
        let result =
            unsafe { talyx_registry_apply((&mut *r.registry as *mut Registry).cast(), op, a, b) };
        if result > 0 && op == 2 && a != 0 {
            if let Some(fence) = &mut r.retirement_receipt {
                fence.allocated_module(a, result as u64);
            }
        }
        result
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
/// Passive fixture diagnostic scalar ABI; no remote route, no body/identity
/// data, no mutation/dispatch or allocation policy. Vector capacities are
/// element storage only, **not** allocator bytes or process RSS.
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_resources_abi() -> u32 {
    1
}
const RESOURCE_FIELDS: usize = 44;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_resources(
    h: *const c_void,
    out: *mut u64,
    len: usize,
) -> i32 {
    if h.is_null() || out.is_null() || len != RESOURCE_FIELDS {
        return -1;
    }
    let r = unsafe { &*h.cast::<Runtime>() };
    let mut v = [0u64; RESOURCE_FIELDS];
    v[0] = 1;
    v[1..5].copy_from_slice(&r.registry.inventory());
    for (i, a) in [
        r.waiting.resources(),
        r.calls.resources(),
        r.streams.resources(),
        r.events.resources(),
    ]
    .iter()
    .enumerate()
    {
        v[5 + 3 * i..8 + 3 * i].copy_from_slice(a);
    }
    v[17] = r.sockets.len() as u64;
    for (key, socket) in &r.sockets {
        let a = socket.resources();
        for i in 0..9 {
            v[18 + i] += a[i];
        }
        if a[1] > v[27] {
            v[27] = a[1];
            v[28] = *key;
        }
        v[29] = v[29].max(a[0]);
        v[30] = v[30].max(a[2]);
    }
    if let Some(p) = &r.promotion {
        v[31] = 1;
        v[32..36].copy_from_slice(&p.resources());
    }
    if let Some(p) = &r.recorded {
        v[36] = 1;
        v[37..41].copy_from_slice(&p.resources());
    }
    // Exact owned plan pointer only. No external pointer exposed.
    if !r.plan.is_null() {
        let a = unsafe { super::retirement::plan_resources(r.plan) };
        v[41] = 1;
        v[42] = a[0];
        v[43] = a[1];
    }
    unsafe {
        *out.cast::<[u64; RESOURCE_FIELDS]>() = v;
    }
    0
}
/// Per-owner independent scalar view for the actual fixture sum oracle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_resource_socket(
    h: *const c_void,
    key: u64,
    out: *mut u64,
    len: usize,
) -> i32 {
    if h.is_null() || out.is_null() || len != 9 {
        return -1;
    }
    let r = unsafe { &*h.cast::<Runtime>() };
    let Some(s) = r.sockets.get(&key) else {
        return -1;
    };
    unsafe {
        *out.cast::<[u64; 9]>() = s.resources();
    }
    0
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
        if let Some(fence) = &r.retirement_receipt {
            if !fence.can_prepare(&r.registry, key, slot, mask) {
                return 0;
            }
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
        if let Some(fence) = &mut r.retirement_receipt {
            fence.prepared(key, slot, mask, next);
        }
        if let Some(evidence) = &mut r.retirement_lifecycle {
            evidence.prepared(key, unsafe { (*out).counts });
        }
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
        if let Some(fence) = &mut r.retirement_receipt {
            if !fence.begin_commit(&r.registry, plan, key, slot, mask) {
                return -1;
            }
        }
        let handles = r.handles(r.plan_mask);
        if !unsafe { rebind_runtime(r.plan, &mut *r.registry, handles) } {
            return -1;
        }
        let result = unsafe { talyx_retire_commit(r.plan, key, slot, mask) };
        if let Some(fence) = &mut r.retirement_receipt {
            fence.applied(result);
        }
        result
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retire_free(h: *mut c_void, plan: u64) -> i32 {
    with_runtime!(h, r, -1, {
        if r.plan.is_null() || plan != r.plan_id {
            return -1;
        }
        if let Some(fence) = &r.retirement_receipt {
            if !fence.can_release(plan) {
                return -1;
            }
        }
        r.free_plan();
        if let Some(fence) = &mut r.retirement_receipt {
            fence.released(plan);
        }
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
    #[test]
    fn passive_resource_snapshot_exact_length_retained_rows_and_no_state_change() {
        unsafe {
            let h = talyx_runtime_new();
            let mut a = [0u64; RESOURCE_FIELDS];
            let mut b = [0u64; RESOURCE_FIELDS];
            assert_eq!(
                talyx_runtime_resources(h, a.as_mut_ptr(), RESOURCE_FIELDS - 1),
                -1
            );
            assert_eq!(
                talyx_runtime_resources(h, a.as_mut_ptr(), RESOURCE_FIELDS),
                0
            );
            assert_eq!(a[0], 1);
            assert!(a[1..].iter().all(|x| *x == 0));
            let origin = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let provider = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let mut rows = [0; 4096];
            assert_eq!(
                talyx_runtime_calls_apply(h, 1, 1, provider, origin, 1, rows.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(talyx_runtime_registry_apply(h, 5, origin, 0), 0);
            let mut out = output();
            let plan = talyx_runtime_retire_prepare(h, origin, 0, 2, &mut out);
            assert_ne!(plan, 0);
            assert_eq!(
                talyx_runtime_resources(h, a.as_mut_ptr(), RESOURCE_FIELDS),
                0
            );
            assert_eq!(&a[1..5], &[2, 0, 1, 1]);
            assert_eq!(a[8], 1);
            assert_eq!(a[41], 1);
            assert_eq!(a[42], 1);
            assert!(a[43] > 0);
            assert_eq!(
                talyx_runtime_resources(h, b.as_mut_ptr(), RESOURCE_FIELDS),
                0
            );
            assert_eq!(a, b);
            let mut s = [0u64; 9];
            assert_eq!(
                talyx_runtime_resource_socket(h, origin, s.as_mut_ptr(), 9),
                -1
            );
            assert_eq!(talyx_runtime_retire_commit(h, plan, origin, 0, 2), 2);
            assert_eq!(
                talyx_runtime_resources(h, b.as_mut_ptr(), RESOURCE_FIELDS),
                0
            );
            assert_eq!(b[8], 0);
            assert_eq!(b[41], 1);
            assert_eq!(b[42], 0);
            assert_eq!(talyx_runtime_retire_free(h, plan), 0);
            assert_eq!(
                talyx_runtime_resources(h, b.as_mut_ptr(), RESOURCE_FIELDS),
                0
            );
            assert_eq!(b[41], 0);
            assert_eq!(b[4], 1); // retained original tombstone
            talyx_runtime_free(h);
        }
    }
}
