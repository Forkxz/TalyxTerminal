//! Bounded two-phase retirement over the existing four native ledgers.
//! No callbacks, body bytes, new routing authority or duplicate selectors.
use super::{Fact, Waiting, calls::Calls, events::Events, registry::Registry, streams::Streams};
use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
};
const W: usize = 1000;
const L: usize = 4096;
const MASK: u32 = 15;
const BAD: i32 = -1;
type Pair<T> = (T, T);
struct Plan {
    registry: *mut Registry,
    key: u64,
    slot: u64,
    mask: u32,
    used: bool,
    waiting: Option<(*mut Waiting, Pair<Waiting>)>,
    calls: Option<(*mut Calls, Pair<Calls>)>,
    streams: Option<(*mut Streams, Pair<Streams>)>,
    events: Option<(*mut Events, Pair<Events>)>,
}
/// Read-only diagnostic of exact plan owned by Runtime. Caller must not
/// pass any external plan pointer; no dereference of stored ledger handles.
pub(super) unsafe fn plan_resources(h: *const c_void) -> [u64; 2] {
    if h.is_null() {
        return [0; 2];
    }
    let p = unsafe { &*h.cast::<Plan>() };
    let mut totals = [0; 2];
    macro_rules! add {
        ($field:ident) => {
            if let Some((_, (a, b))) = &p.$field {
                for row in [a.resources(), b.resources()] {
                    totals[0] += row[0];
                    totals[1] += row[1];
                }
            }
        };
    }
    add!(waiting);
    add!(calls);
    add!(streams);
    add!(events);
    totals
}
#[repr(C)]
pub struct Output {
    pub counts: [u32; 5],
    pub waiting_origin: [u64; W],
    pub waiting_provider: [u64; W],
    pub calls: [u64; L],
    pub streams: [u64; L],
    pub events: [u64; L],
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_retire_abi() -> u32 {
    1
}
/// # Safety
/// Private exact live distinct handles on original owner thread and exact output allocation.
/// Null ledger handles explicitly exclude a poisoned/unavailable domain.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_retire_prepare(
    reg: *mut c_void,
    key: u64,
    slot: u64,
    mask: u32,
    w: *mut c_void,
    c: *mut c_void,
    s: *mut c_void,
    e: *mut c_void,
    out: *mut Output,
) -> *mut c_void {
    let handles = [w, c, s, e];
    if reg.is_null()
        || out.is_null()
        || key == 0
        || mask == 0
        || mask & !MASK != 0
        || handles
            .iter()
            .enumerate()
            .any(|(i, p)| (mask & (1 << i) != 0) == p.is_null())
        || handles
            .iter()
            .enumerate()
            .any(|(i, p)| !p.is_null() && (*p == reg || handles[..i].contains(p)))
    {
        return std::ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| {
        let registry = reg.cast::<Registry>();
        if !unsafe { &*registry }.retired_exact(key, slot) {
            return std::ptr::null_mut();
        }
        let dest = unsafe { &mut *out };
        dest.counts = [0; 5];
        let mut plan = Plan {
            registry,
            key,
            slot,
            mask,
            used: false,
            waiting: None,
            calls: None,
            streams: None,
            events: None,
        };
        if mask & 1 != 0 {
            let handle = w.cast::<Waiting>();
            let old = unsafe { &*handle }.clone();
            let mut next = old.clone();
            let mut f = Fact {
                ticket: 0,
                provider: 0,
                origin: key,
                request: 0,
                kind: 0,
                deadline: 0,
                charge: [0; 3],
            };
            let n = next.apply(3, f, &mut dest.waiting_origin);
            if n < 0 {
                return std::ptr::null_mut();
            }
            dest.counts[0] = n as u32;
            if slot != 0 {
                f.provider = slot;
                let n = next.apply(2, f, &mut dest.waiting_provider);
                if n < 0 {
                    return std::ptr::null_mut();
                }
                dest.counts[1] = n as u32;
            }
            plan.waiting = Some((handle, (old, next)));
        }
        macro_rules! domain {
            ($bit:expr,$ptr:ident,$type:ty,$field:ident,$idx:expr) => {
                if mask & $bit != 0 {
                    let handle = $ptr.cast::<$type>();
                    let old = unsafe { &*handle }.clone();
                    let mut next = old.clone();
                    let n = next.retire_existing(key, &mut dest.$field);
                    if n < 0 {
                        return std::ptr::null_mut();
                    }
                    dest.counts[$idx] = n as u32;
                    plan.$field = Some((handle, (old, next)));
                }
            };
        }
        domain!(2, c, Calls, calls, 2);
        domain!(4, s, Streams, streams, 3);
        domain!(8, e, Events, events, 4);
        Box::into_raw(Box::new(plan)).cast()
    }))
    .unwrap_or(std::ptr::null_mut())
}
/// # Safety
/// Same exact live state owners and plan as prepare. No reentrant callbacks/awaits.
/// Full pre-state equality before any swap, one-shot commit, explicit subset only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_retire_commit(
    h: *mut c_void,
    key: u64,
    slot: u64,
    mask: u32,
) -> i32 {
    if h.is_null() {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let plan = unsafe { &mut *h.cast::<Plan>() };
        if plan.used {
            return BAD;
        }
        plan.used = true;
        if mask == 0
            || mask & !plan.mask != 0
            || key != plan.key
            || slot != plan.slot
            || !unsafe { &*plan.registry }.retired_exact(key, slot)
        {
            return BAD;
        }
        macro_rules! verify {
            ($bit:expr,$field:ident) => {
                if mask & $bit != 0 {
                    let Some((handle, (old, _))) = plan.$field.as_ref() else {
                        return BAD;
                    };
                    if unsafe { &**handle } != old {
                        return BAD;
                    }
                }
            };
        }
        verify!(1, waiting);
        verify!(2, calls);
        verify!(4, streams);
        verify!(8, events);
        // All exact versions verified, no fallible allocation or callbacks in commit.
        macro_rules! install {
            ($bit:expr,$field:ident) => {
                if mask & $bit != 0 {
                    let (handle, (_, next)) = plan.$field.take().unwrap();
                    unsafe {
                        *handle = next;
                    }
                }
            };
        }
        install!(1, waiting);
        install!(2, calls);
        install!(4, streams);
        install!(8, events);
        mask as i32
    }))
    .unwrap_or(BAD)
}
// Runtime owns all states. Renew pointer provenance against its exact
// stable field addresses before the internal commit; no public pairing.
pub(super) unsafe fn rebind_runtime(
    h: *mut c_void,
    registry: *mut Registry,
    handles: [*mut c_void; 4],
) -> bool {
    if h.is_null() {
        return false;
    }
    let p = unsafe { &mut *h.cast::<Plan>() };
    if p.used || p.registry != registry {
        return false;
    }
    macro_rules! rebind {
        ($field:ident,$idx:expr,$typ:ty) => {
            if let Some((ptr, _)) = p.$field.as_mut() {
                let fresh = handles[$idx].cast::<$typ>();
                if fresh != *ptr {
                    return false;
                }
                *ptr = fresh;
            } else if !handles[$idx].is_null() {
                return false;
            }
        };
    }
    rebind!(waiting, 0, Waiting);
    rebind!(calls, 1, Calls);
    rebind!(streams, 2, Streams);
    rebind!(events, 3, Events);
    p.registry = registry;
    true
}
/// # Safety
/// Consume exact private plan once, whether committed or abandoned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_retire_free(h: *mut c_void) {
    if !h.is_null() {
        unsafe {
            drop(Box::from_raw(h.cast::<Plan>()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        calls::*, events::*, registry::*, streams::*, talyx_waiting_apply, talyx_waiting_free,
        talyx_waiting_new,
    };
    fn out() -> Output {
        Output {
            counts: [0; 5],
            waiting_origin: [0; W],
            waiting_provider: [0; W],
            calls: [0; L],
            streams: [0; L],
            events: [0; L],
        }
    }
    #[test]
    fn exact_preflight_and_one_shot_subset() {
        unsafe {
            let reg = talyx_registry_new();
            let slot = talyx_registry_apply(reg, 1, 0, 0) as u64;
            let key = talyx_registry_apply(reg, 2, slot, 1) as u64;
            let peer = talyx_registry_apply(reg, 2, 0, 2) as u64;
            let w = talyx_waiting_new();
            let c = talyx_calls_new();
            let s = talyx_streams_new();
            let e = talyx_events_new();
            let mut ws = [0; W];
            let mut rs = [0; L];
            let mut result = out();
            assert_eq!(
                talyx_waiting_apply(w, 1, 1, slot, key, 1, 1, 10, ws.as_mut_ptr(), W as u32),
                0
            );
            assert_eq!(
                talyx_waiting_apply(w, 1, 2, slot, peer, 1, 1, 11, ws.as_mut_ptr(), W as u32),
                0
            );
            assert_eq!(
                talyx_calls_apply(c, 1, 1, key, key, 1, rs.as_mut_ptr(), L as u32),
                0
            );
            assert_eq!(
                talyx_streams_apply(s, 1, 1, key, peer, 1, rs.as_mut_ptr(), L as u32),
                0
            );
            assert_eq!(
                talyx_events_apply(e, 1, 1, key, 1, 1, rs.as_mut_ptr(), L as u32),
                0
            );
            assert!(talyx_retire_prepare(reg, key, slot, 15, w, c, s, e, &mut result).is_null()); // still live
            assert_eq!(talyx_registry_apply(reg, 5, key, slot), 0);
            let plan = talyx_retire_prepare(reg, key, slot, 15, w, c, s, e, &mut result);
            assert!(!plan.is_null());
            assert_eq!(result.counts, [1, 1, 1, 1, 1]);
            assert_eq!(result.waiting_origin[0], 1);
            assert_eq!(result.waiting_provider[0], 2);
            assert_eq!(result.calls[0], 3); // provider precedence, both roles
            assert_eq!(result.streams[0], 3);
            assert_eq!(result.events[0], 1);
            assert_eq!(
                talyx_waiting_apply(w, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                2
            );
            assert_eq!(
                talyx_calls_apply(c, 5, 0, 0, 0, 0, rs.as_mut_ptr(), L as u32),
                1
            );
            assert_eq!(talyx_retire_commit(plan, key, slot, 13), 13); // exclude call domain
            assert_eq!(talyx_retire_commit(plan, key, slot, 13), BAD);
            assert_eq!(
                talyx_waiting_apply(w, 5, 0, 0, 0, 0, 0, 0, ws.as_mut_ptr(), W as u32),
                0
            );
            assert_eq!(
                talyx_calls_apply(c, 5, 0, 0, 0, 0, rs.as_mut_ptr(), L as u32),
                1
            );
            assert_eq!(
                talyx_streams_apply(s, 6, 0, 0, 0, 0, rs.as_mut_ptr(), L as u32),
                0
            );
            assert_eq!(
                talyx_events_apply(e, 5, 0, 0, 0, 0, rs.as_mut_ptr(), L as u32),
                0
            );
            talyx_retire_free(plan);
            talyx_waiting_free(w);
            talyx_calls_free(c);
            talyx_streams_free(s);
            talyx_events_free(e);
            talyx_registry_free(reg);
        }
    }
    #[test]
    fn stale_full_version_aborts_all_without_partial_commit() {
        unsafe {
            let reg = talyx_registry_new();
            let key = talyx_registry_apply(reg, 2, 0, 2) as u64;
            let peer = talyx_registry_apply(reg, 2, 0, 2) as u64;
            let c = talyx_calls_new();
            let e = talyx_events_new();
            let mut rs = [0; L];
            let mut result = out();
            assert_eq!(
                talyx_calls_apply(c, 1, 1, key, peer, 1, rs.as_mut_ptr(), L as u32),
                0
            );
            assert_eq!(
                talyx_events_apply(e, 1, 1, key, 1, 1, rs.as_mut_ptr(), L as u32),
                0
            );
            assert_eq!(talyx_registry_apply(reg, 5, key, 0), 0);
            let plan = talyx_retire_prepare(
                reg,
                key,
                0,
                10,
                std::ptr::null_mut(),
                c,
                std::ptr::null_mut(),
                e,
                &mut result,
            );
            assert!(!plan.is_null());
            // Add and remove one exact event, same visible rows but different monotonic high.
            assert_eq!(
                talyx_events_apply(e, 1, 2, peer, 2, 1, rs.as_mut_ptr(), L as u32),
                0
            );
            assert_eq!(
                talyx_events_apply(e, 4, 0, peer, 0, 0, rs.as_mut_ptr(), L as u32),
                1
            );
            assert_eq!(talyx_retire_commit(plan, key, 0, 10), BAD);
            assert_eq!(
                talyx_calls_apply(c, 5, 0, 0, 0, 0, rs.as_mut_ptr(), L as u32),
                1
            );
            assert_eq!(
                talyx_events_apply(e, 5, 0, 0, 0, 0, rs.as_mut_ptr(), L as u32),
                1
            );
            talyx_retire_free(plan);
            talyx_calls_free(c);
            talyx_events_free(e);
            talyx_registry_free(reg);
        }
    }
}
