//! Optional local retirement observations, not remote delivery or reclaim proof.
use super::{registry::LIFETIME, runtime::Runtime};
use std::ffi::c_void;
#[derive(Clone, Copy, Default)]
struct LocalRow {
    expected: [u16; 5],
    observed: [u16; 5],
    // Local accepted/intentional skipped/uncertain callback items.
    outcomes: [u16; 3],
    // Observed execution unknown/not_started/failed, never success claim.
    statuses: [u16; 4],
    callbacks: [u16; 3], // returned, uncertain/missing expected, no callback required
    prepared: bool,
    delivery: u8, // 0 absent, 1 begin, 2 complete local observations, 3 uncertain
    socket: u8,   // 0 no observed adoption, 1 owned, 2 actual drop, 3 Host release claim
    faults: u8,   // 1 delivery observation, 2 socket observation; irreversible
}
pub(super) struct LifecycleFence {
    rows: Vec<LocalRow>,
}
impl LifecycleFence {
    fn new() -> Option<Self> {
        let mut rows = Vec::new();
        let n = LIFETIME as usize + 1;
        rows.try_reserve_exact(n).ok()?;
        rows.resize(n, LocalRow::default());
        Some(Self { rows })
    }
    fn row(&self, key: u64) -> Option<&LocalRow> {
        if key == 0 || key > LIFETIME {
            None
        } else {
            self.rows.get(key as usize)
        }
    }
    fn row_mut(&mut self, key: u64) -> Option<&mut LocalRow> {
        if key == 0 || key > LIFETIME {
            None
        } else {
            self.rows.get_mut(key as usize)
        }
    }
    pub(super) fn prepared(&mut self, key: u64, counts: [u32; 5]) {
        let row = self
            .row_mut(key)
            .expect("original allocated retirement key");
        debug_assert!(!row.prepared);
        row.expected = counts.map(|n| u16::try_from(n).expect("original bounded plan count"));
        row.prepared = true;
    }
    pub(super) fn adopted(&mut self, key: u64) {
        let row = self
            .row_mut(key)
            .expect("original allocated socket generation");
        if row.socket != 0 {
            row.faults |= 2;
            return;
        }
        row.socket = 1;
    }
    pub(super) fn dropped(&mut self, key: u64) {
        let row = self
            .row_mut(key)
            .expect("original allocated socket generation");
        if row.socket != 1 {
            row.faults |= 2;
            return;
        }
        row.socket = 2;
    }
    fn storage(&self) -> u64 {
        (self.rows.capacity() * std::mem::size_of::<LocalRow>()) as u64
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_retirement_lifecycle_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_lifecycle_configure(h: *mut c_void) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.retirement_lifecycle.is_some()
        || r.retirement_receipt.is_none()
        || r.registry.inventory()[0] != 0
        || !r.sockets.is_empty()
    {
        return -1;
    }
    let Some(fence) = LifecycleFence::new() else {
        return -1;
    };
    r.retirement_lifecycle = Some(fence);
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_delivery_begin(
    h: *mut c_void,
    key: u64,
    plan: u64,
    expected: *const u32,
    n: usize,
) -> i32 {
    if h.is_null() || expected.is_null() || n != 5 {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if !r
        .retirement_receipt
        .as_ref()
        .is_some_and(|f| f.mirror_claim_exact(key, plan))
    {
        return -1;
    }
    let Some(row) = r.retirement_lifecycle.as_mut().and_then(|f| f.row_mut(key)) else {
        return -1;
    };
    let counts = unsafe { *expected.cast::<[u32; 5]>() };
    if !row.prepared
        || row.delivery != 0
        || row.faults & 1 != 0
        || counts != row.expected.map(u32::from)
    {
        return -1;
    }
    row.delivery = 1;
    0
}
/// Only aggregate scalar observations of exact original callbacks; outcome
/// accepts do not imply external consumption. Missing/uncertain stays so.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_delivery_finish(
    h: *mut c_void,
    key: u64,
    plan: u64,
    values: *const u32,
    n: usize,
    normal: u32,
) -> i32 {
    if h.is_null() || values.is_null() || n != 15 || normal > 1 {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if !r
        .retirement_receipt
        .as_ref()
        .is_some_and(|f| f.mirror_claim_exact(key, plan))
    {
        return -1;
    }
    let Some(row) = r.retirement_lifecycle.as_mut().and_then(|f| f.row_mut(key)) else {
        return -1;
    };
    if row.delivery != 1 || row.faults & 1 != 0 {
        return -1;
    }
    let v = unsafe { *values.cast::<[u32; 15]>() };
    if v[..5]
        .iter()
        .zip(row.expected)
        .any(|(got, want)| *got > u32::from(want))
        || v.iter().any(|x| *x > u16::MAX as u32)
    {
        return -1;
    }
    let callbacks = v[1] + v[2] + v[3];
    if v[5..8].iter().sum::<u32>() != callbacks
        || v[8..11].iter().sum::<u32>() > callbacks
        || v[11] > callbacks
        || v[12..15].iter().sum::<u32>() != callbacks
        || v[13] > v[7]
    {
        return -1;
    }
    for i in 0..5 {
        row.observed[i] = v[i] as u16;
    }
    for i in 0..3 {
        row.outcomes[i] = v[5 + i] as u16;
    }
    for i in 0..4 {
        row.statuses[i] = v[8 + i] as u16;
    }
    for i in 0..3 {
        row.callbacks[i] = v[12 + i] as u16;
    }
    row.delivery = if normal == 1
        && row.expected == row.observed
        && row.outcomes[2] == 0
        && row.callbacks[1] == 0
    {
        2
    } else {
        3
    };
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_delivery_fault(
    h: *mut c_void,
    key: u64,
    plan: u64,
) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if !r
        .retirement_receipt
        .as_ref()
        .is_some_and(|f| f.mirror_claim_exact(key, plan))
    {
        return -1;
    }
    let Some(row) = r.retirement_lifecycle.as_mut().and_then(|f| f.row_mut(key)) else {
        return -1;
    };
    if !row.prepared {
        return -1;
    }
    row.faults |= 1;
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_socket_claim(h: *mut c_void, key: u64) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.sockets.contains_key(&key) {
        return -1;
    }
    let Some(row) = r.retirement_lifecycle.as_mut().and_then(|f| f.row_mut(key)) else {
        return -1;
    };
    if row.socket != 2 || row.faults & 2 != 0 {
        return -1;
    }
    row.socket = 3;
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_socket_fault(h: *mut c_void, key: u64) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    let Some(row) = r.retirement_lifecycle.as_mut().and_then(|f| f.row_mut(key)) else {
        return -1;
    };
    if row.socket == 0 {
        return -1;
    }
    row.faults |= 2;
    0
}
/// Exact local diagnostic only: no terminal authority. Key slot/plan
/// identity remains in original retirement receipt, including uncertainty.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_lifecycle_view(
    h: *const c_void,
    key: u64,
    out: *mut u64,
    n: usize,
) -> i32 {
    if h.is_null() || out.is_null() || n != 27 {
        return -1;
    }
    let r = unsafe { &*h.cast::<Runtime>() };
    let Some(fence) = &r.retirement_lifecycle else {
        return -1;
    };
    let Some(row) = fence.row(key) else { return -1 };
    if !r.registry.active_exact(key) && !r.registry.retired_exact(key, 0) {
        return -1;
    }
    let mut v = [0u64; 27];
    v[..5].copy_from_slice(&[
        u64::from(row.prepared),
        row.delivery as u64,
        row.socket as u64,
        row.faults as u64,
        r.retirement_receipt
            .as_ref()
            .and_then(|f| f.plan_for(key))
            .unwrap_or(0),
    ]);
    v[5..10].copy_from_slice(&row.expected.map(u64::from));
    v[10..15].copy_from_slice(&row.observed.map(u64::from));
    v[15..18].copy_from_slice(&row.outcomes.map(u64::from));
    v[18..22].copy_from_slice(&row.statuses.map(u64::from));
    v[22..25].copy_from_slice(&row.callbacks.map(u64::from));
    v[25] = fence.storage();
    v[26] = key;
    unsafe { *out.cast::<[u64; 27]>() = v };
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{retirement::Output, retirement_receipt::*, runtime::*, runtime_socket::*};
    use std::{
        net::{TcpListener, TcpStream},
        os::fd::IntoRawFd,
    };
    fn out() -> Output {
        Output {
            counts: [0; 5],
            waiting_origin: [0; 1000],
            waiting_provider: [0; 1000],
            calls: [0; 4096],
            streams: [0; 4096],
            events: [0; 4096],
        }
    }
    unsafe fn view(h: *mut c_void, key: u64) -> [u64; 27] {
        let mut v = [0; 27];
        assert_eq!(
            unsafe { talyx_runtime_retirement_lifecycle_view(h, key, v.as_mut_ptr(), 27) },
            0
        );
        v
    }
    #[test]
    fn exact_local_counts_require_mirror_claim_and_distinct_socket_ownership() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_retirement_lifecycle_configure(h), -1);
            assert_eq!(talyx_runtime_retirement_receipt_configure(h), 0);
            assert_eq!(talyx_runtime_retirement_lifecycle_configure(h), 0);
            assert_eq!(talyx_runtime_retirement_lifecycle_configure(h), -1);
            let slot = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
            let key = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let _peer = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            assert_eq!(
                talyx_runtime_socket_adopt(h, key, l.accept().unwrap().0.into_raw_fd()),
                0
            );
            assert_eq!(view(h, key)[2], 1);
            assert_eq!(talyx_runtime_retirement_socket_claim(h, key), -1);
            assert_eq!(talyx_runtime_registry_apply(h, 5, key, slot), 0);
            let mut out = out();
            let plan = talyx_runtime_retire_prepare(h, key, slot, 15, &mut out);
            assert_ne!(plan, 0);
            let counts = [0u32; 5];
            let val = [0u32; 15];
            assert_eq!(
                talyx_runtime_retirement_delivery_begin(h, key, plan, counts.as_ptr(), 5),
                -1
            );
            assert_eq!(talyx_runtime_retire_commit(h, plan, key, slot, 15), 15);
            assert_eq!(talyx_runtime_retire_free(h, plan), 0);
            assert_eq!(talyx_runtime_retirement_confirm(h, plan, key, slot, 15), 0);
            assert_eq!(
                talyx_runtime_retirement_delivery_begin(h, key, plan + 1, counts.as_ptr(), 5),
                -1
            );
            let wrong = [1, 0, 0, 0, 0];
            assert_eq!(
                talyx_runtime_retirement_delivery_begin(h, key, plan, wrong.as_ptr(), 5),
                -1
            );
            assert_eq!(
                talyx_runtime_retirement_delivery_begin(h, key, plan, counts.as_ptr(), 5),
                0
            );
            assert_eq!(
                talyx_runtime_retirement_delivery_begin(h, key, plan, counts.as_ptr(), 5),
                -1
            );
            let mut forged = val;
            forged[5] = 1;
            assert_eq!(
                talyx_runtime_retirement_delivery_finish(h, key, plan, forged.as_ptr(), 15, 1),
                -1
            );
            assert_eq!(
                talyx_runtime_retirement_delivery_finish(h, key, plan, val.as_ptr(), 15, 1),
                0
            );
            assert_eq!(&view(h, key)[..5], &[1, 2, 1, 0, plan]); // local observations, fd still owned
            assert_eq!(
                talyx_runtime_retirement_delivery_finish(h, key, plan, val.as_ptr(), 15, 1),
                -1
            );
            assert_eq!(talyx_runtime_socket_free(h, key), 0);
            assert_eq!(view(h, key)[2], 2);
            let fresh = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            assert_eq!(talyx_runtime_retirement_socket_claim(h, fresh), -1);
            assert_eq!(talyx_runtime_retirement_socket_claim(h, key), 0);
            assert_eq!(talyx_runtime_retirement_socket_claim(h, key), -1);
            assert_eq!(talyx_runtime_retirement_socket_fault(h, key), 0);
            assert_eq!(&view(h, key)[..5], &[1, 2, 3, 2, plan]);
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn uncertain_delivery_keeps_actual_counts_and_no_repeat() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_retirement_receipt_configure(h), 0);
            assert_eq!(talyx_runtime_retirement_lifecycle_configure(h), 0);
            let k = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let provider = talyx_runtime_registry_apply(h, 2, 0, 2) as u64;
            let mut rows = [0; 4096];
            assert_eq!(
                talyx_runtime_calls_apply(h, 1, 1, provider, k, 1, rows.as_mut_ptr(), 4096),
                0
            );
            assert_eq!(talyx_runtime_registry_apply(h, 5, k, 0), 0);
            let mut out = out();
            let p = talyx_runtime_retire_prepare(h, k, 0, 15, &mut out);
            assert_ne!(p, 0);
            assert_eq!(out.counts, [0, 0, 1, 0, 0]);
            assert_eq!(talyx_runtime_retire_commit(h, p, k, 0, 15), 15);
            assert_eq!(talyx_runtime_retire_free(h, p), 0);
            assert_eq!(talyx_runtime_retirement_confirm(h, p, k, 0, 15), 0);
            assert_eq!(
                talyx_runtime_retirement_delivery_begin(h, k, p, out.counts.as_ptr(), 5),
                0
            );
            // One true observed call, uncertain callback/unknown cancelled.
            let values = [0u32, 0, 1, 0, 0, 0, 0, 1, 1, 0, 0, 1, 0, 1, 0];
            assert_eq!(
                talyx_runtime_retirement_delivery_finish(h, k, p, values.as_ptr(), 15, 1),
                0
            );
            let v = view(h, k);
            assert_eq!(v[1], 3);
            assert_eq!(v[17], 1);
            assert_eq!(v[23], 1);
            assert_eq!(talyx_runtime_retirement_delivery_fault(h, k, p), 0);
            assert_eq!(view(h, k)[3], 1);
            assert_eq!(
                talyx_runtime_retirement_delivery_finish(h, k, p, values.as_ptr(), 15, 1),
                -1
            );
            talyx_runtime_free(h);
        }
    }
}
