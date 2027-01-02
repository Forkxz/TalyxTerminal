//! Optional private Runtime-lifetime one-attempt retirement fence.
//! No tombstone reclamation, callback or socket terminal authority.
use super::{
    registry::{LIFETIME, Registry},
    runtime::Runtime,
};
use std::ffi::c_void;

const UNUSED: u8 = 0;
const PREPARED: u8 = 1;
const ATTEMPTED: u8 = 2;
const FULL_APPLIED: u8 = 3;
const SUBSET_APPLIED: u8 = 4;
const FULL_RELEASED: u8 = 5;
const INCOMPLETE_RELEASED: u8 = 6;
const MIRROR_CONFIRMED: u8 = 7;
const FULL: u8 = 15;
#[derive(Default, Clone, Copy)]
struct Receipt {
    plan: u64,
    slot: u32, // Requested stopped-provider scope (0 = original origin-only).
    prepared: u8,
    committed: u8,
    phase: u8,
}
pub(super) struct ReceiptFence {
    rows: Vec<Receipt>,
    latest: Vec<u32>,
    active: Option<u64>,
}
impl ReceiptFence {
    fn new() -> Option<Self> {
        let n = LIFETIME as usize + 1;
        let mut rows = Vec::new();
        let mut latest = Vec::new();
        rows.try_reserve_exact(n).ok()?;
        latest.try_reserve_exact(n).ok()?;
        rows.resize(n, Receipt::default());
        latest.resize(n, 0);
        Some(Self {
            rows,
            latest,
            active: None,
        })
    }
    fn index(key: u64) -> Option<usize> {
        if key == 0 || key > LIFETIME {
            None
        } else {
            Some(key as usize)
        }
    }
    fn row(&self, key: u64) -> Option<&Receipt> {
        self.rows.get(Self::index(key)?)
    }
    pub(super) fn allocated_module(&mut self, slot: u64, key: u64) {
        // Called only after exact original registry operation 2 succeeds.
        // Both keys were allocated by the same bounded original registry.
        self.latest[Self::index(slot).expect("allocated slot")] =
            Self::index(key).expect("allocated key") as u32;
    }
    fn latest(&self, slot: u64) -> Option<u64> {
        self.latest.get(Self::index(slot)?).copied().map(u64::from)
    }
    fn scope_current(&self, reg: &Registry, key: u64, slot: u64) -> bool {
        reg.retired_exact(key, slot)
            && (slot == 0 || (self.latest(slot) == Some(key) && reg.stopped_slot_empty(slot)))
    }
    pub(super) fn can_prepare(&self, reg: &Registry, key: u64, slot: u64, mask: u32) -> bool {
        self.active.is_none()
            && mask != 0
            && mask <= FULL as u32
            && self.row(key).is_some_and(|row| row.phase == UNUSED)
            && self.scope_current(reg, key, slot)
    }
    pub(super) fn prepared(&mut self, key: u64, slot: u64, mask: u32, plan: u64) {
        let i = Self::index(key).expect("checked key");
        self.rows[i] = Receipt {
            plan,
            slot: slot as u32,
            prepared: mask as u8,
            committed: 0,
            phase: PREPARED,
        };
        self.active = Some(key);
    }
    /// Exact actual plan is one attempt even on wrong args/ABA. Foreign
    /// plan number is rejected by owning Runtime before this function.
    pub(super) fn begin_commit(
        &mut self,
        reg: &Registry,
        plan: u64,
        key: u64,
        slot: u64,
        mask: u32,
    ) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        let i = Self::index(active).expect("checked active key");
        let row = self.rows[i];
        if row.phase != PREPARED || row.plan != plan {
            return false;
        }
        self.rows[i].phase = ATTEMPTED;
        active == key
            && row.slot as u64 == slot
            && mask != 0
            && mask <= FULL as u32
            && mask & !(row.prepared as u32) == 0
            && self.scope_current(reg, key, slot)
    }
    pub(super) fn applied(&mut self, result: i32) {
        let Some(active) = self.active else { return };
        let row = &mut self.rows[Self::index(active).expect("checked key")];
        if row.phase == ATTEMPTED && result > 0 && result <= FULL as i32 {
            row.committed = result as u8;
            row.phase = if row.prepared == FULL && row.committed == FULL {
                FULL_APPLIED
            } else {
                SUBSET_APPLIED
            };
        }
    }
    pub(super) fn can_release(&self, plan: u64) -> bool {
        self.active.and_then(|k| self.row(k)).is_some_and(|row| {
            row.plan == plan
                && matches!(
                    row.phase,
                    PREPARED | ATTEMPTED | FULL_APPLIED | SUBSET_APPLIED
                )
        })
    }
    pub(super) fn released(&mut self, plan: u64) {
        let Some(active) = self.active.take() else {
            return;
        };
        let row = &mut self.rows[Self::index(active).expect("checked key")];
        debug_assert_eq!(row.plan, plan);
        row.phase = if row.phase == FULL_APPLIED {
            FULL_RELEASED
        } else {
            INCOMPLETE_RELEASED
        };
    }
    fn abandon(&mut self, key: u64, slot: u64) -> bool {
        if self.active != Some(key) {
            return false;
        }
        let Some(i) = Self::index(key) else {
            return false;
        };
        let row = &mut self.rows[i];
        if row.phase != PREPARED || row.slot as u64 != slot {
            return false;
        }
        // Exact original Host abandoned an uncertain prepare/ack. Keep
        // owning plan for original teardown, never commit or free here.
        row.phase = ATTEMPTED;
        true
    }
    fn confirm(&mut self, reg: &Registry, plan: u64, key: u64, slot: u64, mask: u32) -> bool {
        let Some(i) = Self::index(key) else {
            return false;
        };
        let row = self.rows[i];
        if row.phase != FULL_RELEASED
            || row.plan != plan
            || row.slot as u64 != slot
            || mask != FULL as u32
            || row.prepared != FULL
            || row.committed != FULL
            || !self.scope_current(reg, key, slot)
        {
            return false;
        }
        // Exact Host mirror evidence claim only (not callback completion,
        // no socket free guarantee, not a durable terminal receipt).
        self.rows[i].phase = MIRROR_CONFIRMED;
        true
    }
    pub(super) fn mirror_claim_exact(&self, key: u64, plan: u64) -> bool {
        self.row(key)
            .is_some_and(|row| row.phase == MIRROR_CONFIRMED && row.plan == plan && plan != 0)
    }
    pub(super) fn plan_for(&self, key: u64) -> Option<u64> {
        self.row(key).map(|row| row.plan)
    }
    fn view(&self, reg: &Registry, key: u64) -> Option<[u64; 8]> {
        let row = self.row(key)?;
        let actual_slot = reg.retired_slot(key)?;
        Some([
            row.phase as u64,
            row.plan,
            row.slot as u64,
            row.prepared as u64,
            row.committed as u64,
            self.latest(actual_slot).unwrap_or(0),
            actual_slot,
            (self.rows.capacity() * std::mem::size_of::<Receipt>()
                + self.latest.capacity() * std::mem::size_of::<u32>()) as u64,
        ])
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_retirement_receipt_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_receipt_configure(h: *mut c_void) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.retirement_receipt.is_some()
        || r.registry.inventory()[0] != 0
        || !r.plan.is_null()
        || !r.sockets.is_empty()
        || r.promotion.is_some()
        || r.recorded.is_some()
    {
        return -1;
    }
    let Some(fence) = ReceiptFence::new() else {
        return -1;
    };
    r.retirement_receipt = Some(fence);
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_confirm(
    h: *mut c_void,
    plan: u64,
    key: u64,
    slot: u64,
    mask: u32,
) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    let Some(fence) = &mut r.retirement_receipt else {
        return -1;
    };
    if fence.confirm(&r.registry, plan, key, slot, mask) {
        0
    } else {
        -1
    }
}
/// One fail-closed exact active abandoned prepare; cannot affect another
/// key, already attempted/applied plan, route, callbacks or any socket.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_abandon(
    h: *mut c_void,
    key: u64,
    slot: u64,
) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    let Some(fence) = &mut r.retirement_receipt else {
        return -1;
    };
    if fence.abandon(key, slot) { 0 } else { -1 }
}
/// Read-only private diagnostic. Nothing here authorizes dispatch or reclaim.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_retirement_receipt_view(
    h: *const c_void,
    key: u64,
    out: *mut u64,
    n: usize,
) -> i32 {
    if h.is_null() || out.is_null() || n != 8 {
        return -1;
    }
    let r = unsafe { &*h.cast::<Runtime>() };
    let Some(fence) = &r.retirement_receipt else {
        return -1;
    };
    let Some(row) = fence.view(&r.registry, key) else {
        return -1;
    };
    unsafe { *out.cast::<[u64; 8]>() = row };
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{retirement::Output, runtime::*};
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
    unsafe fn row(h: *mut c_void, key: u64) -> [u64; 8] {
        let mut v = [0; 8];
        assert_eq!(
            unsafe { talyx_runtime_retirement_receipt_view(h, key, v.as_mut_ptr(), 8) },
            0
        );
        v
    }
    unsafe fn window(h: *mut c_void) -> u64 {
        let key = unsafe { talyx_runtime_registry_apply(h, 2, 0, 2) } as u64;
        assert_eq!(unsafe { talyx_runtime_registry_apply(h, 5, key, 0) }, 0);
        key
    }
    #[test]
    fn exact_full_receipt_one_attempt_release_and_mirror_claim() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_retirement_receipt_configure(h), 0);
            assert_eq!(talyx_runtime_retirement_receipt_configure(h), -1);
            let k = window(h);
            assert_eq!(row(h, k)[0], UNUSED as u64);
            let mut out = out();
            let p = talyx_runtime_retire_prepare(h, k, 0, 15, &mut out);
            assert_ne!(p, 0);
            assert_eq!(row(h, k)[..5], [1, p, 0, 15, 0]);
            assert_eq!(talyx_runtime_retire_prepare(h, k, 0, 15, &mut out), 0);
            assert_eq!(talyx_runtime_retire_commit(h, p + 1, k, 0, 15), -1);
            assert_eq!(talyx_runtime_retire_free(h, p + 1), -1);
            assert_eq!(talyx_runtime_retire_commit(h, p, k, 0, 15), 15);
            assert_eq!(row(h, k)[..5], [3, p, 0, 15, 15]);
            assert_eq!(talyx_runtime_retirement_confirm(h, p, k, 0, 15), -1);
            assert_eq!(talyx_runtime_retire_commit(h, p, k, 0, 15), -1);
            assert_eq!(talyx_runtime_retire_free(h, p), 0);
            assert_eq!(row(h, k)[..5], [5, p, 0, 15, 15]);
            assert_eq!(talyx_runtime_retire_prepare(h, k, 0, 15, &mut out), 0);
            assert_eq!(talyx_runtime_retirement_confirm(h, p + 1, k, 0, 15), -1);
            assert_eq!(talyx_runtime_retirement_confirm(h, p, k, 1, 15), -1);
            assert_eq!(talyx_runtime_retirement_confirm(h, p, k, 0, 13), -1);
            assert_eq!(talyx_runtime_retirement_confirm(h, p, k, 0, 15), 0);
            assert_eq!(row(h, k)[..5], [7, p, 0, 15, 15]);
            assert_eq!(talyx_runtime_retirement_confirm(h, p, k, 0, 15), -1);
            assert_eq!(talyx_runtime_retire_prepare(h, k, 0, 15, &mut out), 0);
            assert_eq!(row(h, k)[7], 20 * (LIFETIME + 1));
            let mut invalid = [0; 8];
            assert_eq!(
                talyx_runtime_retirement_receipt_view(h, u64::MAX, invalid.as_mut_ptr(), 8),
                -1
            );
            assert_eq!(
                talyx_runtime_retirement_receipt_view(h, k, invalid.as_mut_ptr(), 7),
                -1
            );
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn no_old_stopped_slot_before_or_after_generation_aba() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_retirement_receipt_configure(h), 0);
            let slot = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
            let k = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            assert_eq!(talyx_runtime_registry_apply(h, 5, k, slot), 0);
            let mut out = out();
            let p = talyx_runtime_retire_prepare(h, k, slot, 15, &mut out);
            assert_ne!(p, 0);
            let fresh = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            // Exact old plan predates even a full new generation lifecycle;
            // current is empty again, but last generation is fresh.
            assert_eq!(talyx_runtime_registry_apply(h, 5, fresh, slot), 0);
            assert_eq!(talyx_runtime_retire_commit(h, p, k, slot, 15), -1);
            assert_eq!(row(h, k)[..5], [2, p, slot, 15, 0]);
            assert_eq!(row(h, k)[5], fresh);
            assert_eq!(talyx_runtime_retire_free(h, p), 0);
            assert_eq!(row(h, k)[0], INCOMPLETE_RELEASED as u64);
            assert_eq!(talyx_runtime_retire_prepare(h, k, 0, 15, &mut out), 0);
            // Old generation with no previous attempt: stale nonzero slot
            // still refused, even if no current module; origin-only valid.
            let latest = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            assert_eq!(talyx_runtime_registry_apply(h, 5, latest, slot), 0);
            assert_eq!(
                talyx_runtime_retire_prepare(h, fresh, slot, 15, &mut out),
                0
            );
            assert_eq!(row(h, fresh)[0], UNUSED as u64);
            let p = talyx_runtime_retire_prepare(h, fresh, 0, 15, &mut out);
            assert_ne!(p, 0);
            assert_eq!(talyx_runtime_retire_commit(h, p, fresh, 0, 15), 15);
            assert_eq!(talyx_runtime_retire_free(h, p), 0);
            assert_eq!(talyx_runtime_retirement_confirm(h, p, fresh, 0, 15), 0);
            assert_eq!(row(h, fresh)[5..7], [latest, slot]);
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn incomplete_and_abandoned_exact_plan_no_retry_or_confirmation() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_retirement_receipt_configure(h), 0);
            let mut out = out();
            for case in 0..3 {
                let k = window(h);
                let p = talyx_runtime_retire_prepare(h, k, 0, 15, &mut out);
                assert_ne!(p, 0);
                if case == 0 {
                    assert_eq!(talyx_runtime_retire_commit(h, p, k, 0, 13), 13);
                    assert_eq!(row(h, k)[..5], [4, p, 0, 15, 13]);
                } else if case == 1 {
                    assert_eq!(talyx_runtime_retire_commit(h, p, k + 1, 0, 15), -1);
                    assert_eq!(talyx_runtime_retire_commit(h, p, k, 0, 15), -1);
                }
                assert_eq!(talyx_runtime_retire_free(h, p), 0);
                assert_eq!(row(h, k)[0], INCOMPLETE_RELEASED as u64);
                assert_eq!(talyx_runtime_retirement_confirm(h, p, k, 0, 15), -1);
                assert_eq!(talyx_runtime_retire_prepare(h, k, 0, 15, &mut out), 0);
            }
            talyx_runtime_free(h);
        }
    }
    #[test]
    fn hidden_prepare_exact_abandon_blocks_even_known_plan_id() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_retirement_receipt_configure(h), 0);
            let k = window(h);
            let peer = window(h);
            let mut out = out();
            let p = talyx_runtime_retire_prepare(h, k, 0, 15, &mut out);
            assert_ne!(p, 0);
            assert_eq!(talyx_runtime_retirement_abandon(h, peer, 0), -1);
            assert_eq!(talyx_runtime_retirement_abandon(h, k, 1), -1);
            assert_eq!(row(h, k)[0], PREPARED as u64);
            assert_eq!(talyx_runtime_retirement_abandon(h, k, 0), 0);
            assert_eq!(row(h, k)[0], ATTEMPTED as u64);
            assert_eq!(talyx_runtime_retirement_abandon(h, k, 0), -1);
            assert_eq!(talyx_runtime_retire_commit(h, p, k, 0, 15), -1);
            assert_eq!(talyx_runtime_retire_free(h, p), 0);
            assert_eq!(row(h, k)[0], INCOMPLETE_RELEASED as u64);
            assert_eq!(talyx_runtime_retire_prepare(h, k, 0, 15, &mut out), 0);
            assert_ne!(talyx_runtime_retire_prepare(h, peer, 0, 15, &mut out), 0);
            talyx_runtime_free(h);
        }
    }
}
