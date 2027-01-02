//! Host-lifetime opaque endpoint generations. No names, body, auth credentials or callbacks.
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
};
const LIVE: usize = 4096;
const SLOTS: usize = 1024;
const LIFETIME: u64 = 65536;
const BAD: i64 = -1;
#[derive(Clone, Copy)]
struct Endpoint {
    slot: u64,
    ready: bool,
    socket_taken: bool,
}
#[derive(Default)]
pub(super) struct Registry {
    high: u64,
    slots: BTreeSet<u64>,
    current: BTreeMap<u64, u64>,
    endpoints: BTreeMap<u64, Endpoint>,
    retired: BTreeMap<u64, u64>,
}
impl Registry {
    pub(super) fn claim_socket(&mut self, key: u64) -> bool {
        let Some(row) = self.endpoints.get_mut(&key) else {
            return false;
        };
        if row.slot == 0
            || row.ready
            || row.socket_taken
            || self.current.get(&row.slot) != Some(&key)
        {
            return false;
        }
        row.socket_taken = true;
        true
    }
    pub(super) fn slot_known(&self, slot: u64) -> bool {
        self.slots.contains(&slot)
    }
    pub(super) fn active_exact(&self, key: u64) -> bool {
        self.endpoints.contains_key(&key)
    }
    pub(super) fn ready_module_exact(&self, key: u64) -> bool {
        self.endpoints.get(&key).is_some_and(|row| {
            row.slot != 0
                && row.ready
                && row.socket_taken
                && self.current.get(&row.slot) == Some(&key)
        })
    }
    pub(super) fn ready_exact(&self, slot: u64, key: u64) -> bool {
        self.current.get(&slot) == Some(&key)
            && self
                .endpoints
                .get(&key)
                .is_some_and(|r| r.slot == slot && r.ready)
    }
    pub(super) fn inventory(&self) -> [u64; 4] {
        [
            self.high,
            self.slots.len() as u64,
            self.endpoints.len() as u64,
            self.retired.len() as u64,
        ]
    }
    pub(super) fn retired_exact(&self, key: u64, slot: u64) -> bool {
        self.retired
            .get(&key)
            .is_some_and(|s| slot == 0 || *s == slot)
    }
    fn next(&mut self) -> Option<u64> {
        if self.high >= LIFETIME {
            return None;
        }
        self.high += 1;
        Some(self.high)
    }
    fn apply(&mut self, op: u32, a: u64, b: u64) -> i64 {
        match op {
            1 if a == 0 && b == 0 && self.slots.len() < SLOTS => match self.next() {
                Some(id) => {
                    self.slots.insert(id);
                    id as i64
                }
                None => BAD,
            },
            2 if self.endpoints.len() < LIVE
                && ((a != 0
                    && b == 1
                    && self.slots.contains(&a)
                    && !self.current.contains_key(&a))
                    || (a == 0 && b == 2)) =>
            {
                let Some(id) = self.next() else {
                    return BAD;
                };
                self.endpoints.insert(
                    id,
                    Endpoint {
                        slot: a,
                        ready: b == 2,
                        socket_taken: false,
                    },
                );
                if a != 0 {
                    self.current.insert(a, id);
                }
                id as i64
            }
            3 if a != 0 && b != 0 && self.current.get(&b) == Some(&a) => {
                let Some(row) = self.endpoints.get_mut(&a) else {
                    return BAD;
                };
                if row.slot != b {
                    return BAD;
                }
                row.ready = true;
                0
            }
            4 if b == 0 => self
                .endpoints
                .get(&a)
                .map_or(0, |r| if r.ready { 2 } else { 1 }),
            5 if a != 0 => {
                let Some(row) = self.endpoints.get(&a) else {
                    return BAD;
                };
                if row.slot != b || (b != 0 && self.current.get(&b) != Some(&a)) {
                    return BAD;
                }
                self.endpoints.remove(&a);
                self.retired.insert(a, b);
                if b != 0 {
                    self.current.remove(&b);
                }
                0
            }
            6 if b == 0 && self.slots.contains(&a) => self
                .current
                .get(&a)
                .filter(|id| self.endpoints.get(id).is_some_and(|r| r.ready))
                .copied()
                .unwrap_or(0) as i64,
            _ => BAD,
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_registry_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_registry_new() -> *mut c_void {
    Box::into_raw(Box::new(Registry::default())).cast()
}
/// # Safety
/// Private live registry handle on original owner thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_registry_apply(h: *mut c_void, op: u32, a: u64, b: u64) -> i64 {
    if h.is_null() {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        unsafe { &mut *h.cast::<Registry>() }.apply(op, a, b)
    }))
    .unwrap_or(BAD)
}
/// # Safety
/// Consume private live handle once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_registry_free(h: *mut c_void) {
    if !h.is_null() {
        unsafe {
            drop(Box::from_raw(h.cast::<Registry>()));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_generation_and_provider_phase() {
        let mut r = Registry::default();
        let a = r.apply(1, 0, 0) as u64;
        let b = r.apply(1, 0, 0) as u64;
        let old = r.apply(2, a, 1) as u64;
        let window = r.apply(2, 0, 2) as u64;
        assert_eq!(r.apply(4, old, 0), 1);
        assert_eq!(r.apply(4, window, 0), 2);
        assert_eq!(r.apply(2, a, 1), BAD);
        assert_eq!(r.apply(3, old, b), BAD);
        assert_eq!(r.apply(6, a, 0), 0);
        assert_eq!(r.apply(3, old, a), 0);
        assert_eq!(r.apply(6, a, 0), old as i64);
        assert_eq!(r.apply(5, old, b), BAD);
        assert_eq!(r.apply(5, old, a), 0);
        assert_eq!(r.apply(4, old, 0), 0);
        let fresh = r.apply(2, a, 1) as u64;
        assert!(fresh > old);
        assert_eq!(r.apply(3, old, a), BAD);
        assert_eq!(r.apply(5, old, a), BAD);
        assert_eq!(r.apply(3, fresh, a), 0);
        assert_eq!(r.apply(6, a, 0), fresh as i64);
        assert_eq!(r.apply(4, window, 0), 2);
    }
    #[test]
    fn never_reuses_bounded_identity() {
        let mut r = Registry::default();
        for id in 1..=LIFETIME {
            assert_eq!(r.apply(2, 0, 2), id as i64);
            assert_eq!(r.apply(5, id, 0), 0);
        }
        assert_eq!(r.apply(2, 0, 2), BAD);
        assert_eq!(r.apply(1, 0, 0), BAD);
    }
}
