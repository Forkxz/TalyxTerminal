//! Active stream subscriptions only. Events remain original Python.
use std::panic::{AssertUnwindSafe, catch_unwind};
const LIMIT: usize = 4096;
const BAD: i32 = -1;
const FULL: i32 = -2;
const DUPLICATE: i32 = -3;
#[derive(Clone, Copy, PartialEq, Eq)]
struct Fact {
    ticket: u64,
    provider: u64,
    origin: u64,
    subscription: u64,
}
#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct Streams {
    rows: Vec<Fact>,
    high: u64,
}
impl Streams {
    /// Diagnostic live rows, reserved vector element bytes and monotonic high.
    pub(super) fn resources(&self) -> [u64; 3] {
        [
            self.rows.len() as u64,
            (self.rows.capacity() * std::mem::size_of::<Fact>()) as u64,
            self.high,
        ]
    }

    pub(super) fn promote_existing(
        &mut self,
        ticket: u64,
        provider: u64,
        origin: u64,
        request: u64,
    ) -> i32 {
        let mut out = [0; LIMIT];
        self.apply(
            1,
            Fact {
                ticket,
                provider,
                origin,
                subscription: request,
            },
            &mut out,
        )
    }

    pub(super) fn retire_existing(&mut self, endpoint: u64, out: &mut [u64; LIMIT]) -> i32 {
        self.apply(
            5,
            Fact {
                ticket: 0,
                origin: endpoint,
                provider: 0,
                subscription: 0,
            },
            out,
        )
    }

    fn apply(&mut self, op: u32, key: Fact, out: &mut [u64; LIMIT]) -> i32 {
        match op {
            1 => {
                if key.ticket <= self.high
                    || key.ticket > u64::MAX / 2
                    || key.provider == 0
                    || key.origin == 0
                    || key.subscription == 0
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
            2 | 3 => {
                // Item does not retire; end retires exact provider only.
                if key.ticket == 0 || key.provider == 0 {
                    return BAD;
                }
                if let Some(i) = self
                    .rows
                    .iter()
                    .position(|r| r.ticket == key.ticket && r.provider == key.provider)
                {
                    out[0] = self.rows[i].ticket;
                    if op == 3 {
                        self.rows.remove(i);
                    }
                    1
                } else {
                    0
                }
            }
            4 => {
                if key.origin == 0 || key.subscription == 0 {
                    return BAD;
                }
                let mut n = 0;
                self.rows.retain(|r| {
                    if r.origin == key.origin && r.subscription == key.subscription {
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
                if key.origin == 0 {
                    return BAD;
                }
                let mut n = 0;
                self.rows.retain(|r| {
                    if r.provider == key.origin {
                        out[n] = r.ticket * 2 + 1;
                        n += 1;
                        false
                    } else if r.origin == key.origin {
                        out[n] = r.ticket * 2;
                        n += 1;
                        false
                    } else {
                        true
                    }
                });
                n as i32
            }
            6 => {
                for (x, r) in out.iter_mut().zip(&self.rows) {
                    *x = r.ticket;
                }
                self.rows.len() as i32
            }
            7 => {
                // Original Host shutdown/exact internal drop already
                // selects the actual authorized scope. No arbitrary prefix.
                if key.ticket == 0 || key.origin == 0 || key.provider == 0 {
                    return BAD;
                }
                if let Some(i) = self.rows.iter().position(|r| {
                    r.ticket == key.ticket && r.origin == key.origin && r.provider == key.provider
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
pub extern "C" fn talyx_streams_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_streams_new() -> *mut std::ffi::c_void {
    Box::into_raw(Box::new(Streams::default())).cast()
}
/// # Safety
/// Private live owner-thread handle and disjoint writable [u64;4096].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_streams_apply(
    handle: *mut std::ffi::c_void,
    op: u32,
    ticket: u64,
    provider: u64,
    origin: u64,
    subscription: u64,
    out: *mut u64,
    capacity: u32,
) -> i32 {
    if handle.is_null() || out.is_null() || capacity as usize != LIMIT {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let state = unsafe { &mut *handle.cast::<Streams>() };
        let out = unsafe { &mut *out.cast::<[u64; LIMIT]>() };
        state.apply(
            op,
            Fact {
                ticket,
                provider,
                origin,
                subscription,
            },
            out,
        )
    }))
    .unwrap_or(BAD)
}
/// # Safety
/// Consume exact live handle once with no active call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_streams_free(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle.cast::<Streams>()));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn f(t: u64, p: u64, o: u64, s: u64) -> Fact {
        Fact {
            ticket: t,
            provider: p,
            origin: o,
            subscription: s,
        }
    }
    #[test]
    fn item_end_origin_and_endpoint_exactness() {
        let mut q = Streams::default();
        let mut out = [0; LIMIT];
        assert_eq!(q.apply(1, f(1, 2, 3, 4), &mut out), 0);
        assert_eq!(q.apply(1, f(2, 8, 3, 4), &mut out), DUPLICATE);
        assert_eq!(q.apply(1, f(2, 2, 5, 4), &mut out), 0);
        assert_eq!(q.apply(2, f(1, 8, 0, 0), &mut out), 0);
        assert_eq!(q.apply(2, f(1, 2, 0, 0), &mut out), 1);
        assert_eq!(q.apply(2, f(1, 2, 0, 0), &mut out), 1);
        assert_eq!(q.apply(3, f(1, 2, 0, 0), &mut out), 1);
        assert_eq!(q.apply(2, f(1, 2, 0, 0), &mut out), 0);
        assert_eq!(q.apply(3, f(1, 2, 0, 0), &mut out), 0);
        assert_eq!(q.apply(4, f(0, 0, 3, 4), &mut out), 0);
        assert_eq!(q.apply(1, f(3, 5, 5, 6), &mut out), 0);
        assert_eq!(q.apply(5, f(0, 0, 5, 0), &mut out), 2);
        assert_eq!(&out[..2], &[4, 7]);
        assert_eq!(q.apply(1, f(3, 5, 5, 6), &mut out), BAD);
    }
    #[test]
    fn bounded_capacity_and_exact_shutdown_drop() {
        let mut q = Streams::default();
        let mut out = [0; LIMIT];
        for i in 1..=LIMIT as u64 {
            assert_eq!(q.apply(1, f(i, 2, 3, i), &mut out), 0);
        }
        assert_eq!(q.apply(1, f(4097, 4, 3, 4097), &mut out), FULL);
        assert_eq!(q.apply(7, f(2, 4, 3, 0), &mut out), 0);
        assert_eq!(q.apply(7, f(2, 2, 3, 0), &mut out), 1);
        assert_eq!(q.apply(1, f(4097, 4, 3, 4097), &mut out), 0);
        assert_eq!(q.apply(6, f(0, 0, 0, 0), &mut out), 4096);
        assert_eq!(&out[..2], &[1, 3]);
        assert_eq!(out[4095], 4097);
    }
}
