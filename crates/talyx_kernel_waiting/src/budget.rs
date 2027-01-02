//! Explicit fixture-only aggregate *logical outbound frame allocation* ceiling.
//! Charged from exact owning sockets and private staged frames, not counters
//! that can drift on a partial pump, poison, abort or transfer. Single owner
//! thread/GIL and no callback or pump during native prepare/commit.
//! No payload, authority, production threshold or allocator/RSS claim.
use super::runtime::Runtime;
use std::ffi::c_void;
#[derive(Clone, Copy)]
pub(super) struct Budget {
    limit: u64,
    headroom: u64,
}
#[derive(Clone, Copy)]
struct State {
    allocated: u64,
    staged: u64,
    charged: u64,
    reservations: [(u64, u64); 2],
    owner_count: u64,
}
impl Runtime {
    fn state(&self, budget: Budget) -> Option<State> {
        let reservations = [
            self.promotion.as_ref().map_or((0, 0), |p| p.reservation()),
            self.recorded.as_ref().map_or((0, 0), |p| p.reservation()),
        ];
        let mut state = State {
            allocated: 0,
            staged: 0,
            charged: 0,
            reservations,
            owner_count: self.sockets.len() as u64,
        };
        for (key, s) in &self.sockets {
            let queued = s.allocated_wire();
            state.allocated = state.allocated.checked_add(queued)?;
            let staged = reservations
                .iter()
                .filter(|(k, _)| k == key)
                .try_fold(0u64, |a, (_, n)| a.checked_add(*n))?;
            state.charged = state
                .charged
                .checked_add(queued.checked_add(staged)?.max(budget.headroom))?;
        }
        for (key, n) in reservations {
            state.staged = state.staged.checked_add(n)?;
            // An old generation's outstanding private frame can survive its
            // socket until exact plan abort/free. It must remain charged.
            if n > 0 && !self.sockets.contains_key(&key) {
                state.charged = state.charged.checked_add(n)?;
            }
        }
        if state.allocated.checked_add(state.staged)? > state.charged {
            return None;
        }
        Some(state)
    }
    pub(super) fn budget_allows(&self, key: u64, n: u64) -> bool {
        let Some(b) = self.budget else {
            return true;
        };
        let Some(s) = self.sockets.get(&key) else {
            return false;
        };
        let Some(state) = self.state(b) else {
            return false;
        };
        let Some(usage) = state
            .reservations
            .iter()
            .filter(|(k, _)| *k == key)
            .try_fold(s.allocated_wire(), |a, (_, n)| a.checked_add(*n))
        else {
            return false;
        };
        // Reserve before any frame allocation, exact one-owner charge.
        if state.charged > b.limit {
            return false;
        }
        let Some(next) = usage.checked_add(n) else {
            return false;
        };
        let extra = next.max(b.headroom) - usage.max(b.headroom);
        state
            .charged
            .checked_add(extra)
            .is_some_and(|v| v <= b.limit)
    }
    pub(super) fn budget_adopt(&self) -> bool {
        let Some(b) = self.budget else {
            return true;
        };
        self.state(b)
            .and_then(|s| s.charged.checked_add(b.headroom))
            .is_some_and(|v| v <= b.limit)
    }
}
// Once before original registry allocations/sockets, explicit sealed fixture.
// Existing nonconfigured paths remain as before, no mid-Host shrinking.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_budget_configure(
    h: *mut c_void,
    limit: u64,
    headroom: u64,
) -> i32 {
    if h.is_null() || limit == 0 || headroom == 0 || headroom > limit || headroom > 32 * 1024 * 1024
    {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.budget.is_some()
        || r.registry.inventory()[0] != 0
        || !r.sockets.is_empty()
        || r.promotion.is_some()
        || r.recorded.is_some()
        || !r.plan.is_null()
    {
        return -1;
    }
    r.budget = Some(Budget { limit, headroom });
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_budget_abi() -> u32 {
    1
}
// Diagnostic/safety receipt; no authority. Output [limit,headroom,allocated,
// staged,charged,owners,promotion_owner,promotion_bytes,recorded_owner,
// recorded_bytes]; used by independent Python sum mirror in selected mode.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_budget_snapshot(
    h: *const c_void,
    out: *mut u64,
    len: usize,
) -> i32 {
    if h.is_null() || out.is_null() || len != 10 {
        return -1;
    }
    let r = unsafe { &*h.cast::<Runtime>() };
    let Some(b) = r.budget else {
        return -1;
    };
    let Some(s) = r.state(b) else {
        return -1;
    };
    if s.charged > b.limit {
        return -1;
    }
    unsafe {
        *out.cast::<[u64; 10]>() = [
            b.limit,
            b.headroom,
            s.allocated,
            s.staged,
            s.charged,
            s.owner_count,
            s.reservations[0].0,
            s.reservations[0].1,
            s.reservations[1].0,
            s.reservations[1].1,
        ];
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{promotion::*, recorded_send::*, runtime::*, runtime_send::*, runtime_socket::*};
    use std::{
        io::Read,
        net::{TcpListener, TcpStream},
        os::fd::IntoRawFd,
        time::Duration,
    };

    unsafe fn worker(h: *mut c_void, existing: Option<u64>) -> (u64, u64, TcpStream) {
        let slot =
            existing.unwrap_or_else(|| unsafe { talyx_runtime_registry_apply(h, 1, 0, 0) } as u64);
        let key = unsafe { talyx_runtime_registry_apply(h, 2, slot, 1) } as u64;
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        assert_eq!(
            unsafe { talyx_runtime_socket_adopt(h, key, l.accept().unwrap().0.into_raw_fd()) },
            0
        );
        assert_eq!(unsafe { talyx_runtime_registry_apply(h, 3, key, slot) }, 0);
        (slot, key, peer)
    }
    #[test]
    fn exact_budget_staged_transfer_abort_partial_owner_release_and_raw_refusal() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_budget_configure(h, 64, 16), 0);
            assert_eq!(talyx_runtime_budget_configure(h, 128, 16), -1);
            let (_, o, mut origin) = worker(h, None);
            let (slot, p, mut peer) = worker(h, None);
            let head = b"{}";
            let body = b"opaque";
            let raw =
                |key| talyx_runtime_socket_enqueue(h, key, head.as_ptr(), 2, body.as_ptr(), 6);
            let snap = || {
                let mut out = [0; 10];
                assert_eq!(talyx_runtime_budget_snapshot(h, out.as_mut_ptr(), 10), 0);
                out
            };
            assert_eq!(snap()[4], 32);
            assert_eq!(raw(p), 0);
            assert_eq!(raw(p), 0);
            assert_eq!(snap()[2..6], [32, 0, 48, 2]);
            let mut po = [0; 6];
            let mut ack = [0; 10];
            let plan = talyx_recorded_send_prepare(
                h,
                1,
                o,
                p,
                1,
                head.as_ptr(),
                2,
                body.as_ptr(),
                6,
                po.as_mut_ptr(),
            );
            assert_ne!(plan, 0);
            assert_eq!(snap()[2..10], [32, 16, 64, 2, 0, 0, p, 16]);
            assert_eq!(raw(p), -7); // no eviction or poison on aggregate refusal
            assert_eq!(raw(o), 0); // reserved healthy peer allocation
            assert_eq!(snap()[2..6], [48, 16, 64, 2]);
            assert_eq!(talyx_recorded_send_abort(h, plan, 1, o, p, 1), 1);
            assert_eq!(snap()[2..6], [48, 0, 48, 2]);
            let mut waiting = [0; 1000];
            assert_eq!(
                talyx_runtime_waiting_apply(h, 1, 1, slot, o, 2, 1, 20, waiting.as_mut_ptr(), 1000),
                0
            );
            let plan = talyx_runtime_promote_recorded_prepare(
                h,
                1,
                slot,
                o,
                2,
                1,
                20,
                p,
                2,
                2,
                10,
                head.as_ptr(),
                2,
                body.as_ptr(),
                6,
                po.as_mut_ptr(),
            );
            assert_ne!(plan, 0);
            assert_eq!(snap()[2..10], [48, 16, 64, 2, p, 16, 0, 0]);
            assert_eq!(
                talyx_runtime_promote_recorded_commit(h, plan, 11, ack.as_mut_ptr()),
                1
            );
            assert_eq!(snap()[2..10], [48, 16, 64, 2, 0, 0, p, 16]);
            assert_eq!(talyx_runtime_promote_free(h, plan), 0);
            assert_eq!(talyx_recorded_send_commit(h, plan, ack.as_mut_ptr()), 1);
            assert_eq!(snap()[2..10], [64, 0, 64, 2, 0, 0, 0, 0]);
            assert_eq!(talyx_recorded_send_free(h, plan), 0);
            let mut direct = [0; 9];
            assert_eq!(
                talyx_runtime_read_send(
                    h,
                    1,
                    3,
                    o,
                    p,
                    3,
                    head.as_ptr(),
                    2,
                    body.as_ptr(),
                    6,
                    direct.as_mut_ptr()
                ),
                5
            );
            assert_eq!(direct, [0; 9]);
            assert_eq!(raw(p), -7);
            // Both original queues intact; whole-frame pump releases allocation.
            assert_eq!(talyx_runtime_socket_pump(h, o), 0);
            origin
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut one = [0; 16];
            origin.read_exact(&mut one).unwrap();
            assert_eq!(snap()[2..6], [48, 0, 64, 2]); // idle reserved headroom persists
            assert_eq!(talyx_runtime_socket_pump(h, p), 0);
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut all = [0; 48];
            peer.read_exact(&mut all).unwrap();
            assert_eq!(&all[..16], &all[16..32]);
            assert_eq!(&all[16..32], &all[32..]);
            assert_eq!(snap()[2..6], [0, 0, 32, 2]);
            let plan = talyx_recorded_send_prepare(
                h,
                4,
                o,
                p,
                4,
                head.as_ptr(),
                2,
                body.as_ptr(),
                6,
                po.as_mut_ptr(),
            );
            assert_ne!(plan, 0);
            assert_eq!(talyx_runtime_registry_apply(h, 5, p, slot), 0);
            assert_eq!(talyx_runtime_socket_free(h, p), 0);
            assert_eq!(snap()[2..10], [0, 16, 32, 1, 0, 0, p, 16]); // orphan staged still charged
            let (_, fresh, _) = worker(h, Some(slot));
            assert!(fresh > p);
            assert_eq!(snap()[4], 48);
            assert_eq!(talyx_recorded_send_commit(h, plan, ack.as_mut_ptr()), -1);
            assert_eq!(talyx_recorded_send_abort(h, plan, 4, o, p, 4), 1);
            assert_eq!(snap()[2..6], [0, 0, 32, 2]);
            assert_eq!(talyx_runtime_socket_free(h, p), -1);
            assert_eq!(talyx_runtime_socket_free(h, fresh), 0);
            assert_eq!(talyx_runtime_socket_free(h, o), 0);
            assert_eq!(snap()[2..6], [0, 0, 0, 0]);
            talyx_runtime_free(h);
        }
    }
}
