//! Passive event subscription registry. Opaque ids only, no event bodies
//! or publisher authorization. Original Host owns delivery order.
use std::panic::{AssertUnwindSafe, catch_unwind};
const LIMIT: usize = 4096;
const BAD: i32 = -1;
const FULL: i32 = -2;
const DUPLICATE: i32 = -3;
#[derive(Clone, Copy, PartialEq, Eq)]
struct Fact {
    ticket: u64,
    origin: u64,
    subscription: u64,
    capability: u64,
}
#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct Events {
    rows: Vec<Fact>,
    high: u64,
}
impl Events {
    /// Diagnostic live rows, reserved vector element bytes and monotonic high.
    pub(super) fn resources(&self) -> [u64; 3] {
        [
            self.rows.len() as u64,
            (self.rows.capacity() * std::mem::size_of::<Fact>()) as u64,
            self.high,
        ]
    }

    pub(super) fn retire_existing(&mut self, endpoint: u64, out: &mut [u64; LIMIT]) -> i32 {
        self.apply(
            4,
            Fact {
                ticket: 0,
                origin: endpoint,
                subscription: 0,
                capability: 0,
            },
            out,
        )
    }

    fn apply(&mut self, op: u32, key: Fact, out: &mut [u64; LIMIT]) -> i32 {
        match op {
            1 => {
                if key.ticket <= self.high
                    || key.origin == 0
                    || key.subscription == 0
                    || key.capability == 0
                {
                    return BAD;
                }
                if self
                    .rows
                    .iter()
                    .any(|r| r.origin == key.origin && r.subscription == key.subscription)
                {
                    return DUPLICATE;
                }
                if self.rows.len() >= LIMIT {
                    return FULL;
                }
                self.high = key.ticket;
                self.rows.push(key);
                0
            }
            2 => {
                // Membership selection only; no retained publications,
                // cursor, replay or event data. Python owns delivery order.
                if key.capability == 0 {
                    return BAD;
                }
                let mut n = 0;
                for r in &self.rows {
                    if r.capability == key.capability {
                        out[n] = r.ticket;
                        n += 1;
                    }
                }
                n as i32
            }
            3 | 4 => {
                if key.origin == 0 || (op == 3 && key.subscription == 0) {
                    return BAD;
                }
                let mut n = 0;
                self.rows.retain(|r| {
                    if r.origin == key.origin && (op == 4 || r.subscription == key.subscription) {
                        out[n] = r.ticket;
                        n += 1;
                        false
                    } else {
                        true
                    }
                });
                n as i32
            }
            5 => {
                for (x, r) in out.iter_mut().zip(&self.rows) {
                    *x = r.ticket;
                }
                self.rows.len() as i32
            }
            6 => {
                // Original internal exact prefix/drop policy has already
                // selected this original entry; verify all opaque keys.
                if key.ticket == 0
                    || key.origin == 0
                    || key.subscription == 0
                    || key.capability == 0
                {
                    return BAD;
                }
                if let Some(i) = self.rows.iter().position(|r| {
                    r.ticket == key.ticket
                        && r.origin == key.origin
                        && r.subscription == key.subscription
                        && r.capability == key.capability
                }) {
                    out[0] = self.rows.remove(i).ticket;
                    1
                } else {
                    0
                }
            }
            _ => BAD,
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_events_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_events_new() -> *mut std::ffi::c_void {
    Box::into_raw(Box::new(Events::default())).cast()
}
/// # Safety
/// Private live owner-thread handle and disjoint writable [u64;4096].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_events_apply(
    handle: *mut std::ffi::c_void,
    op: u32,
    ticket: u64,
    origin: u64,
    subscription: u64,
    capability: u64,
    out: *mut u64,
    capacity: u32,
) -> i32 {
    if handle.is_null() || out.is_null() || capacity as usize != LIMIT {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let state = unsafe { &mut *handle.cast::<Events>() };
        let out = unsafe { &mut *out.cast::<[u64; LIMIT]>() };
        state.apply(
            op,
            Fact {
                ticket,
                origin,
                subscription,
                capability,
            },
            out,
        )
    }))
    .unwrap_or(BAD)
}
/// # Safety
/// Consume exact live handle once, with no active call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_events_free(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle.cast::<Events>()));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn f(t: u64, o: u64, s: u64, c: u64) -> Fact {
        Fact {
            ticket: t,
            origin: o,
            subscription: s,
            capability: c,
        }
    }
    #[test]
    fn membership_retirement_and_no_replay() {
        let mut q = Events::default();
        let mut out = [0; LIMIT];
        assert_eq!(q.apply(1, f(1, 2, 3, 4), &mut out), 0);
        assert_eq!(q.apply(1, f(2, 2, 3, 8), &mut out), DUPLICATE);
        assert_eq!(q.apply(1, f(2, 9, 3, 4), &mut out), 0);
        assert_eq!(q.apply(1, f(3, 2, 7, 8), &mut out), 0);
        assert_eq!(q.apply(2, f(0, 0, 0, 4), &mut out), 2);
        assert_eq!(&out[..2], &[1, 2]);
        assert_eq!(q.apply(2, f(0, 0, 0, 4), &mut out), 2);
        assert_eq!(&out[..2], &[1, 2]);
        assert_eq!(q.apply(3, f(0, 2, 3, 0), &mut out), 1);
        assert_eq!(out[0], 1);
        assert_eq!(q.apply(6, f(2, 9, 3, 8), &mut out), 0);
        assert_eq!(q.apply(4, f(0, 2, 0, 0), &mut out), 1);
        assert_eq!(out[0], 3);
        assert_eq!(q.apply(2, f(0, 0, 0, 4), &mut out), 1);
        assert_eq!(out[0], 2);
        assert_eq!(q.apply(6, f(2, 9, 3, 4), &mut out), 1);
        assert_eq!(q.apply(2, f(0, 0, 0, 4), &mut out), 0);
        assert_eq!(q.apply(1, f(3, 2, 7, 8), &mut out), BAD);
    }
    #[test]
    fn exact_capacity_and_distinct_capability() {
        let mut q = Events::default();
        let mut out = [0; LIMIT];
        for i in 1..=LIMIT as u64 {
            assert_eq!(q.apply(1, f(i, 2, i, 4), &mut out), 0);
        }
        assert_eq!(q.apply(1, f(4097, 2, 4097, 8), &mut out), FULL);
        assert_eq!(q.apply(2, f(0, 0, 0, 8), &mut out), 0);
        assert_eq!(q.apply(6, f(1, 2, 1, 4), &mut out), 1);
        assert_eq!(q.apply(1, f(4097, 2, 4097, 8), &mut out), 0);
        assert_eq!(q.apply(5, f(0, 0, 0, 0), &mut out), 4096);
        assert_eq!(&out[..2], &[2, 3]);
        assert_eq!(out[4095], 4097);
        assert_eq!(q.apply(2, f(0, 0, 0, 8), &mut out), 1);
        assert_eq!(out[0], 4097);
    }
}
