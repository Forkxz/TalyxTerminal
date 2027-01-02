//! Explicit selected receive-side logical Vec capacity. Not RSS, TCP queues,
//! Python extraction copies, waiting bodies or outbound reservations.
use super::{framing::BUFFER, runtime::Runtime};
use std::ffi::c_void;

#[derive(Clone, Copy)]
pub(super) struct ReceiveBudget {
    limit: u64,
    owner: u64,
    pub(super) headroom: u64,
}
impl Runtime {
    fn receive_charge(&self, b: ReceiveBudget) -> Option<(u64, u64)> {
        self.sockets
            .values()
            .try_fold((0u64, 0u64), |(used, charge), s| {
                let cap = s.decoder_capacity();
                if cap > b.owner {
                    return None;
                }
                Some((
                    used.checked_add(cap)?,
                    charge.checked_add(cap.max(b.headroom))?,
                ))
            })
    }
    pub(super) fn receive_adopt(&self) -> bool {
        let Some(b) = self.receive_budget else {
            return true;
        };
        self.receive_charge(b)
            .and_then(|(_, charge)| charge.checked_add(b.headroom))
            .is_some_and(|n| n <= b.limit)
    }
    pub(super) fn receive_allowance(&self, key: u64) -> Option<usize> {
        let b = self.receive_budget?;
        let (_, charge) = self.receive_charge(b)?;
        if charge > b.limit {
            return None;
        }
        let own = self.sockets.get(&key)?.decoder_capacity();
        // Others retain exact reserved headroom even when idle; retired
        // owners count until original selector teardown actually frees them.
        let others = charge.checked_sub(own.max(b.headroom))?;
        Some(b.owner.min(b.limit.checked_sub(others)?) as usize)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_receive_budget_abi() -> u32 {
    1
}
/// Configure once, before original registry begins admitting endpoints.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_receive_budget_configure(
    h: *mut c_void,
    limit: u64,
    owner: u64,
    headroom: u64,
) -> i32 {
    if h.is_null() || headroom == 0 || headroom > owner || owner > BUFFER as u64 || owner > limit {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.receive_budget.is_some() || r.registry.inventory()[0] != 0 || !r.sockets.is_empty() {
        return -1;
    }
    r.receive_budget = Some(ReceiveBudget {
        limit,
        owner,
        headroom,
    });
    0
}
/// Exact aggregate receipt (limit,owner,headroom,allocated,charged,sockets).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_receive_budget_snapshot(
    h: *mut c_void,
    out: *mut u64,
    n: usize,
) -> i32 {
    if h.is_null() || out.is_null() || n != 6 {
        return -1;
    }
    let r = unsafe { &*h.cast::<Runtime>() };
    let Some(b) = r.receive_budget else {
        return -1;
    };
    let Some((used, charge)) = r.receive_charge(b) else {
        return -1;
    };
    if charge > b.limit {
        return -1;
    }
    let row = [
        b.limit,
        b.owner,
        b.headroom,
        used,
        charge,
        r.sockets.len() as u64,
    ];
    unsafe { std::ptr::copy_nonoverlapping(row.as_ptr(), out, row.len()) };
    0
}

/// Optional bounded bulk scalar receipt. Exact current owner count is passed
/// by the independently maintained Python registry, not a native allocation hint.
/// Budget charge and decoder resource totals remain independent traversals.
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_receive_bulk_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_receive_bulk(
    h: *const c_void,
    out: *mut u64,
    n: usize,
) -> i32 {
    if h.is_null() || out.is_null() || !(9..=9 + 4 * 65536).contains(&n) || (n - 9) % 4 != 0 {
        return -1;
    }
    let r = unsafe { &*h.cast::<Runtime>() };
    let Some(b) = r.receive_budget else { return -1 };
    if n != 9 + 4 * r.sockets.len() {
        return -1;
    }
    let Some((used, charge)) = r.receive_charge(b) else {
        return -1;
    };
    if charge > b.limit {
        return -1;
    }
    let (mut count, mut pending, mut capacity) = (0u64, 0u64, 0u64);
    // No payload/queue scan or registry mutation, stable sorted keys.
    let row = unsafe { std::slice::from_raw_parts_mut(out, n) };
    for ((key, socket), slot) in r.sockets.iter().zip(row[9..].chunks_exact_mut(4)) {
        let a = socket.decoder_resources();
        if !(a[0] <= a[1] && a[1] <= a[2] && a[2] <= b.owner) {
            return -1;
        }
        slot.copy_from_slice(&[*key, a[0], a[1], a[2]]);
        count += 1;
        let Some(p) = pending.checked_add(a[0]) else {
            return -1;
        };
        pending = p;
        let Some(c) = capacity.checked_add(a[2]) else {
            return -1;
        };
        capacity = c;
    }
    if capacity != used {
        return -1;
    }
    row[..9].copy_from_slice(&[
        b.limit,
        b.owner,
        b.headroom,
        used,
        charge,
        r.sockets.len() as u64,
        count,
        pending,
        capacity,
    ]);
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        runtime::{talyx_runtime_free, talyx_runtime_new, talyx_runtime_registry_apply},
        runtime_socket::{
            talyx_runtime_socket_adopt, talyx_runtime_socket_free, talyx_runtime_socket_recv,
        },
    };
    use std::net::{TcpListener, TcpStream};
    use std::os::fd::IntoRawFd;
    fn pair() -> (i32, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        (l.accept().unwrap().0.into_raw_fd(), p)
    }
    #[test]
    fn receive_budget_configure_exact_owner_retired_still_charged_until_free() {
        unsafe {
            let h = talyx_runtime_new();
            assert_eq!(talyx_runtime_receive_budget_configure(h, 1, 2, 1), -1);
            assert_eq!(
                talyx_runtime_receive_budget_configure(h, 2 * 65536, 2 * 65536, 65536),
                0
            );
            assert_eq!(
                talyx_runtime_receive_budget_configure(h, 2 * 65536, 2 * 65536, 65536),
                -1
            );
            let mut out = [0u64; 6];
            assert_eq!(
                talyx_runtime_receive_budget_snapshot(h, out.as_mut_ptr(), 5),
                -1
            );
            let mut ids = Vec::new();
            let mut peers = Vec::new();
            for _ in 0..2 {
                let slot = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
                let key = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
                let (fd, p) = pair();
                peers.push(p);
                assert_eq!(talyx_runtime_socket_adopt(h, key, fd), 0);
                assert_eq!(talyx_runtime_registry_apply(h, 3, key, slot), 0);
                ids.push((slot, key));
            }
            assert_eq!(
                talyx_runtime_receive_budget_snapshot(h, out.as_mut_ptr(), 6),
                0
            );
            assert_eq!(out, [131072, 131072, 65536, 0, 131072, 2]);
            let mut bulk = [0u64; 17];
            assert_eq!(talyx_runtime_receive_bulk(h, bulk.as_mut_ptr(), 16), -1);
            assert_eq!(talyx_runtime_receive_bulk(h, bulk.as_mut_ptr(), 17), 0);
            assert_eq!(&bulk[..9], &[131072, 131072, 65536, 0, 131072, 2, 2, 0, 0]);
            assert_eq!(&bulk[9..], &[ids[0].1, 0, 0, 0, ids[1].1, 0, 0, 0]);

            assert_eq!(talyx_runtime_registry_apply(h, 5, ids[0].1, ids[0].0), 0);
            assert_eq!(talyx_runtime_socket_recv(h, ids[0].1), -1);
            assert_eq!(
                talyx_runtime_receive_budget_snapshot(h, out.as_mut_ptr(), 6),
                0
            );
            assert_eq!(out, [131072, 131072, 65536, 0, 131072, 2]);
            assert_eq!(talyx_runtime_receive_bulk(h, bulk.as_mut_ptr(), 17), 0);
            assert_eq!(bulk[9], ids[0].1);
            let slot = talyx_runtime_registry_apply(h, 1, 0, 0) as u64;
            let key = talyx_runtime_registry_apply(h, 2, slot, 1) as u64;
            let (fd, _peer) = pair();
            assert_eq!(talyx_runtime_socket_adopt(h, key, fd), -1);
            assert_eq!(talyx_runtime_socket_free(h, ids[0].1), 0);
            assert_eq!(talyx_runtime_socket_free(h, ids[0].1), -1);
            assert_eq!(
                talyx_runtime_receive_budget_snapshot(h, out.as_mut_ptr(), 6),
                0
            );
            assert_eq!(out, [131072, 131072, 65536, 0, 65536, 1]);
            assert_eq!(talyx_runtime_receive_bulk(h, bulk.as_mut_ptr(), 13), 0);
            assert_eq!(bulk[9], ids[1].1);
            assert_eq!(talyx_runtime_receive_bulk(h, bulk.as_mut_ptr(), 17), -1);
            let (fd, _peer) = pair();
            assert_eq!(talyx_runtime_socket_adopt(h, key, fd), 0);
            assert_eq!(talyx_runtime_registry_apply(h, 3, key, slot), 0);
            assert_eq!(
                talyx_runtime_receive_budget_snapshot(h, out.as_mut_ptr(), 6),
                0
            );
            assert_eq!(out, [131072, 131072, 65536, 0, 131072, 2]);
            talyx_runtime_free(h);
        }
    }
}
