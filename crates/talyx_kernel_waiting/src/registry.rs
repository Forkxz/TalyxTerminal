//! Host-lifetime opaque endpoint generations. No names, body, auth credentials or callbacks.
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
};
const LIVE: usize = 4096;
const SLOTS: usize = 1024;
pub(super) const LIFETIME: u64 = 65536;
const BAD: i64 = -1;
#[derive(Clone, Copy)]
struct Endpoint {
    slot: u64,
    ready: bool,
    socket_taken: bool,
}
// Exact alternate representation only; no deletion, reuse or changed cap.
enum Retired {
    Map(BTreeMap<u64, u64>),
    Indexed { cells: Vec<u32>, count: usize },
}
impl Default for Retired {
    fn default() -> Self {
        Self::Map(BTreeMap::new())
    }
}
impl Retired {
    fn indexed() -> Option<Self> {
        let mut cells = Vec::new();
        let n = LIFETIME as usize + 1;
        cells.try_reserve_exact(n).ok()?;
        cells.resize(n, 0);
        Some(Self::Indexed { cells, count: 0 })
    }
    fn len(&self) -> usize {
        match self {
            Self::Map(m) => m.len(),
            Self::Indexed { count, .. } => *count,
        }
    }
    fn slot(&self, key: u64) -> Option<u64> {
        match self {
            Self::Map(m) => m.get(&key).copied(),
            Self::Indexed { cells, .. } => {
                let index = usize::try_from(key).ok()?;
                cells.get(index)?.checked_sub(1).map(u64::from)
            }
        }
    }
    fn record(&mut self, key: u64, slot: u64) -> bool {
        if key == 0 || key > LIFETIME || slot > LIFETIME {
            return false;
        }
        match self {
            Self::Map(m) => {
                // Original ordered map, single exact key lookup.
                match m.entry(key) {
                    std::collections::btree_map::Entry::Vacant(v) => {
                        v.insert(slot);
                    }
                    std::collections::btree_map::Entry::Occupied(_) => return false,
                }
            }
            Self::Indexed { cells, count } => {
                if cells[key as usize] != 0 {
                    return false;
                }
                cells[key as usize] = slot as u32 + 1;
                *count += 1;
            }
        }
        true
    }
    // Fixed exact output only for disposable diagnostic comparisons.
    // Map node allocation capacity is opaque (u64::MAX), logical key/value
    // bytes are not an allocator measurement. Indexed backing bytes are
    // actual Vec capacity * element size (allocator overhead excluded).
    fn view(&self, cells: &mut [u32]) -> [u64; 4] {
        let count = self.len() as u64;
        match self {
            Self::Map(m) => {
                cells.fill(0);
                for (key, slot) in m {
                    cells[*key as usize] = *slot as u32 + 1;
                }
                [0, count, count * 16, u64::MAX]
            }
            Self::Indexed { cells: owned, .. } => {
                cells.copy_from_slice(owned);
                [
                    1,
                    count,
                    count * 16,
                    (owned.capacity() * std::mem::size_of::<u32>()) as u64,
                ]
            }
        }
    }
}
#[derive(Default)]
pub(super) struct Registry {
    high: u64,
    slots: BTreeSet<u64>,
    current: BTreeMap<u64, u64>,
    endpoints: BTreeMap<u64, Endpoint>,
    retired: Retired,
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
    pub(super) fn retired_slot(&self, key: u64) -> Option<u64> {
        self.retired.slot(key)
    }
    pub(super) fn stopped_slot_empty(&self, slot: u64) -> bool {
        self.slots.contains(&slot) && !self.current.contains_key(&slot)
    }
    pub(super) fn retired_exact(&self, key: u64, slot: u64) -> bool {
        self.retired
            .slot(key)
            .is_some_and(|s| slot == 0 || s == slot)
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
                if !self.retired.record(a, b) {
                    return BAD;
                }
                self.endpoints.remove(&a);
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
// Configuration cannot convert an already used owner or switch back.
impl Registry {
    fn compact_retention(&mut self) -> bool {
        if self.high != 0 || !matches!(self.retired, Retired::Map(_)) || self.retired.len() != 0 {
            return false;
        }
        let Some(indexed) = Retired::indexed() else {
            return false;
        };
        self.retired = indexed;
        true
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_retention_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retention_configure(h: *mut c_void) -> i32 {
    if h.is_null() {
        return -1;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let r = unsafe { &mut *h.cast::<super::runtime::Runtime>() };
        if r.registry.compact_retention() {
            0
        } else {
            -1
        }
    }))
    .unwrap_or(-1)
}
/// Private exact read-only owner diagnostic. No additional route or auth.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retention_view(
    h: *const c_void,
    cells: *mut u32,
    n: usize,
    stats: *mut u64,
    m: usize,
) -> i32 {
    if h.is_null() || cells.is_null() || stats.is_null() || n != LIFETIME as usize + 1 || m != 4 {
        return -1;
    }
    let r = unsafe { &*h.cast::<super::runtime::Runtime>() };
    let dest = unsafe { std::slice::from_raw_parts_mut(cells, n) };
    let result = r.registry.retired.view(dest);
    unsafe {
        *stats.cast::<[u64; 4]>() = result;
    }
    0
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
    // Test-build only allocator instrumentation, thread-local scope around
    // retired representation allocations, not the shipped cdylib or Host.
    // Reports requested Layout bytes, not malloc metadata/physical RSS.
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
    };
    thread_local! {
        static TRACK:Cell<Option<i64>>=const {Cell::new(None)};
    }
    struct TrackAllocator;
    fn track(delta: i64) {
        let _ = TRACK.try_with(|t| {
            if let Some(n) = t.get() {
                t.set(Some(n + delta));
            }
        });
    }
    unsafe impl GlobalAlloc for TrackAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                track(layout.size() as i64);
            }
            p
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let p = unsafe { System.alloc_zeroed(layout) };
            if !p.is_null() {
                track(layout.size() as i64);
            }
            p
        }
        unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
            track(-(layout.size() as i64));
            unsafe { System.dealloc(p, layout) }
        }
        unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            let n = unsafe { System.realloc(p, layout, size) };
            if !n.is_null() {
                track(size as i64 - layout.size() as i64);
            }
            n
        }
    }
    #[global_allocator]
    static ALLOCATOR: TrackAllocator = TrackAllocator;

    #[test]
    fn measure_exact_retired_backing_allocations() {
        // Same monotonically ascending window generations as actual churn.
        // No Host or other thread allocations attributed. Fixed sample array
        // resides on stack. Drop both containers while tracking.
        let mut result = [[0i64; 17]; 2];
        for mode in 0..2 {
            TRACK.with(|t| t.set(Some(0)));
            let mut r = if mode == 0 {
                Retired::default()
            } else {
                Retired::indexed().unwrap()
            };
            result[mode][0] = TRACK.with(|t| t.get().unwrap());
            let mut at = 1;
            for n in 1..=65528 {
                assert!(r.record(n + 7, 0));
                if n % 4096 == 0 || n == 65528 {
                    result[mode][at] = TRACK.with(|t| t.get().unwrap());
                    at += 1;
                }
            }
            assert_eq!(at, 17);
            drop(r);
            assert_eq!(TRACK.with(|t| t.replace(None)), Some(0));
        }
        assert!(result[0][16] > result[1][16]);
        assert_eq!(result[1], [4 * (LIFETIME + 1) as i64; 17]);
        println!("RETENTION_ALLOC_REQUESTED_BYTES_MAP {:?}", result[0]);
        println!("RETENTION_ALLOC_REQUESTED_BYTES_INDEXED {:?}", result[1]);
    }

    #[test]
    fn compact_exact_sparse_full_lifetime_and_live_caps() {
        let mut old = Registry::default();
        let mut new = Registry::default();
        assert!(new.compact_retention());
        assert!(!new.compact_retention());
        let drive = |old: &mut Registry, new: &mut Registry, op, a, b| {
            let x = old.apply(op, a, b);
            assert_eq!(x, new.apply(op, a, b), "{:?}", (op, a, b));
            assert_eq!(old.inventory(), new.inventory());
            x
        };
        // Sparse IDs: stable slots, windows, pending and ready module generations.
        let a = drive(&mut old, &mut new, 1, 0, 0) as u64;
        let b = drive(&mut old, &mut new, 1, 0, 0) as u64;
        let first = drive(&mut old, &mut new, 2, a, 1) as u64;
        let window = drive(&mut old, &mut new, 2, 0, 2) as u64;
        assert_eq!(drive(&mut old, &mut new, 5, first, b), BAD);
        assert_eq!(drive(&mut old, &mut new, 3, first, a), 0);
        assert_eq!(drive(&mut old, &mut new, 5, first, a), 0);
        assert_eq!(drive(&mut old, &mut new, 5, window, 0), 0);
        let fresh = drive(&mut old, &mut new, 2, a, 1) as u64;
        assert_eq!(drive(&mut old, &mut new, 5, first, a), BAD);
        assert_eq!(drive(&mut old, &mut new, 3, first, a), BAD);
        for key in [
            0,
            a,
            b,
            first,
            window,
            fresh,
            LIFETIME,
            LIFETIME + 1,
            u64::MAX,
        ] {
            for slot in [0, a, b, LIFETIME, LIFETIME + 1, u64::MAX] {
                assert_eq!(old.retired_exact(key, slot), new.retired_exact(key, slot));
            }
        }
        assert!(new.retired_exact(first, 0) && new.retired_exact(first, a));
        assert!(
            !new.retired_exact(first, b)
                && !new.retired_exact(fresh, 0)
                && !new.retired_exact(a, 0)
        );
        assert!(new.retired_exact(window, 0) && !new.retired_exact(window, a));
        // No conversion on used map, preserve exact live cap.
        assert!(!old.compact_retention());
        let mut active = Vec::new();
        for _ in 1..LIVE {
            active.push(drive(&mut old, &mut new, 2, 0, 2) as u64);
        }
        assert_eq!(drive(&mut old, &mut new, 2, 0, 2), BAD);
        for k in active {
            assert_eq!(drive(&mut old, &mut new, 5, k, 0), 0);
        }
        assert_eq!(drive(&mut old, &mut new, 5, fresh, a), 0);
        while old.high < LIFETIME {
            let k = drive(&mut old, &mut new, 2, 0, 2) as u64;
            assert_eq!(drive(&mut old, &mut new, 5, k, 0), 0);
            assert!(new.retired_exact(k, 0));
            assert!(!new.retired_exact(k, a));
        }
        assert_eq!(drive(&mut old, &mut new, 2, 0, 2), BAD);
        assert_eq!(drive(&mut old, &mut new, 1, 0, 0), BAD);
        let mut x = vec![0; LIFETIME as usize + 1];
        let mut y = x.clone();
        let a_stats = old.retired.view(&mut x);
        let b_stats = new.retired.view(&mut y);
        assert_eq!(x, y);
        assert_eq!(a_stats[1..3], b_stats[1..3]);
        assert_eq!(a_stats[0], 0);
        assert_eq!(b_stats[0], 1);
        assert_eq!(b_stats[3], 4 * (LIFETIME + 1));
        assert_eq!(y[0], 0);
        assert_eq!(y[LIFETIME as usize], 1);
        assert_eq!(new.inventory(), [LIFETIME, 2, 0, LIFETIME - 2]);
        assert!(!new.retired.record(first, b));
        assert!(!new.retired.record(0, 0));
        assert!(!new.retired.record(LIFETIME + 1, 0));
        assert!(new.retired_exact(first, a));
    }
    #[test]
    fn compact_runtime_configuration_and_exact_view() {
        unsafe {
            use crate::runtime::{
                talyx_runtime_free, talyx_runtime_new, talyx_runtime_registry_apply,
            };
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_retention_configure(h), 0);
            assert_eq!(talyx_runtime_retention_configure(h), -1);
            let k = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            assert_eq!(talyx_runtime_registry_apply(h, 5, k, 0), 0);
            let mut cells = vec![0; LIFETIME as usize + 1];
            let mut stats = [0u64; 4];
            assert_eq!(
                talyx_runtime_retention_view(
                    h,
                    cells.as_mut_ptr(),
                    cells.len() - 1,
                    stats.as_mut_ptr(),
                    4
                ),
                -1
            );
            assert_eq!(
                talyx_runtime_retention_view(
                    h,
                    cells.as_mut_ptr(),
                    cells.len(),
                    stats.as_mut_ptr(),
                    3
                ),
                -1
            );
            assert_eq!(
                talyx_runtime_retention_view(
                    h,
                    cells.as_mut_ptr(),
                    cells.len(),
                    stats.as_mut_ptr(),
                    4
                ),
                0
            );
            assert_eq!(stats, [1, 1, 16, 4 * (LIFETIME + 1)]);
            assert_eq!(cells[k as usize], 1);
            assert_eq!(cells.iter().filter(|x| **x != 0).count(), 1);
            talyx_runtime_free(h);
        }
    }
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
