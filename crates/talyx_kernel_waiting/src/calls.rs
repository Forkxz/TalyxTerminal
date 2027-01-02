//! In-flight call ledger; scalar identities, no actual endpoint/body data.
use std::panic::{AssertUnwindSafe, catch_unwind};
const LIMIT: usize = 4096;
const BAD: i32 = -1;
const FULL: i32 = -2;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fact {
    ticket: u64,
    provider: u64,
    origin: u64,
    request: u64,
    provisional: bool,
}
#[derive(Default, Clone, PartialEq, Eq)]
pub(super) struct Calls {
    rows: Vec<Fact>,
    high: u64,
}
impl Calls {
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
                request: request,
                provisional: false,
            },
            &mut out,
        )
    }

    pub(super) fn reserve_recorded(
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
                request,
                provisional: true,
            },
            &mut out,
        )
    }
    pub(super) fn recorded_phase(
        &self,
        ticket: u64,
        provider: u64,
        origin: u64,
        request: u64,
    ) -> i32 {
        match self.rows.iter().find(|r| r.ticket == ticket) {
            None => 0,
            Some(r) if r.provider == provider && r.origin == origin && r.request == request => {
                if r.provisional { 1 } else { 2 }
            }
            _ => -1,
        }
    }
    pub(super) fn abort_recorded(
        &mut self,
        ticket: u64,
        provider: u64,
        origin: u64,
        request: u64,
    ) -> i32 {
        match self.recorded_phase(ticket, provider, origin, request) {
            0 => 0,
            1 => {
                self.rows.retain(|r| r.ticket != ticket);
                1
            }
            _ => -1,
        }
    }
    pub(super) fn commit_recorded(
        &mut self,
        ticket: u64,
        provider: u64,
        origin: u64,
        request: u64,
    ) -> bool {
        if self.recorded_phase(ticket, provider, origin, request) != 1 {
            return false;
        }
        self.rows
            .iter_mut()
            .find(|r| r.ticket == ticket)
            .unwrap()
            .provisional = false;
        true
    }
    pub(super) fn retire_existing(&mut self, endpoint: u64, out: &mut [u64; LIMIT]) -> i32 {
        self.apply(
            4,
            Fact {
                ticket: 0,
                origin: endpoint,
                provider: 0,
                request: 0,
                provisional: false,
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
                    || key.request == 0
                {
                    return BAD;
                }
                if self.rows.len() >= LIMIT {
                    return FULL;
                }
                self.high = key.ticket;
                self.rows.push(key);
                0
            }
            2 => {
                // Exact provider and ticket reply, remove once only.
                if key.ticket == 0 || key.provider == 0 {
                    return BAD;
                }
                if let Some(i) = self.rows.iter().position(|r| {
                    r.ticket == key.ticket && r.provider == key.provider && !r.provisional
                }) {
                    out[0] = self.rows.remove(i).ticket;
                    1
                } else {
                    0
                }
            }
            3 => {
                // Origin cancellation does not drop the original call
                // while it waits for the provider's authoritative answer.
                if key.origin == 0 || key.request == 0 {
                    return BAD;
                }
                let mut n = 0;
                for row in &self.rows {
                    if row.origin == key.origin && row.request == key.request {
                        out[n] = row.ticket;
                        n += 1;
                    }
                }
                n as i32
            }
            4 => {
                // Both roles share identical opaque endpoint keys.
                // Provider precedence matches original Router.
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
            5 => {
                for (x, r) in out.iter_mut().zip(&self.rows) {
                    *x = r.ticket;
                }
                self.rows.len() as i32
            }
            6 => {
                for (x, r) in out.iter_mut().zip(&self.rows) {
                    *x = r.ticket * 2 + u64::from(r.provisional)
                }
                self.rows.len() as i32
            }
            _ => BAD,
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_calls_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_calls_new() -> *mut std::ffi::c_void {
    Box::into_raw(Box::new(Calls::default())).cast()
}
/// # Safety
/// Private single Host owner-thread live handle and distinct writable
/// exact [u64;4096] allocation are required.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_calls_apply(
    handle: *mut std::ffi::c_void,
    op: u32,
    ticket: u64,
    provider: u64,
    origin: u64,
    request: u64,
    out: *mut u64,
    capacity: u32,
) -> i32 {
    if handle.is_null() || out.is_null() || capacity as usize != LIMIT {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let state = unsafe { &mut *handle.cast::<Calls>() };
        let out = unsafe { &mut *out.cast::<[u64; LIMIT]>() };
        state.apply(
            op,
            Fact {
                ticket,
                provider,
                origin,
                request,
                provisional: false,
            },
            out,
        )
    }))
    .unwrap_or(BAD)
}
/// # Safety
/// Consume the exact owned live handle once; no active call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_calls_free(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle.cast::<Calls>()));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn f(t: u64, p: u64, o: u64, r: u64) -> Fact {
        Fact {
            ticket: t,
            provider: p,
            origin: o,
            request: r,
            provisional: false,
        }
    }
    #[test]
    fn reply_cancel_disconnect_precedence() {
        let mut q = Calls::default();
        let mut out = [0; LIMIT];
        for x in [f(1, 3, 7, 8), f(2, 7, 7, 8), f(3, 9, 7, 8), f(4, 7, 3, 6)] {
            assert_eq!(q.apply(1, x, &mut out), 0);
        }
        assert_eq!(q.apply(2, f(1, 9, 0, 0), &mut out), 0);
        assert_eq!(q.apply(3, f(0, 0, 7, 8), &mut out), 3);
        assert_eq!(&out[..3], &[1, 2, 3]);
        assert_eq!(q.apply(2, f(1, 3, 0, 0), &mut out), 1);
        assert_eq!(out[0], 1);
        assert_eq!(q.apply(2, f(1, 3, 0, 0), &mut out), 0);
        assert_eq!(q.apply(4, f(0, 0, 7, 0), &mut out), 3);
        assert_eq!(&out[..3], &[5, 6, 9]);
        assert_eq!(q.apply(5, f(0, 0, 0, 0), &mut out), 0);
        assert_eq!(q.apply(1, f(4, 7, 3, 6), &mut out), BAD);
    }
    #[test]
    fn bounded_admission_and_reuse() {
        let mut q = Calls::default();
        let mut out = [0; LIMIT];
        for i in 1..=LIMIT as u64 {
            assert_eq!(q.apply(1, f(i, 1, 2, 3), &mut out), 0);
        }
        assert_eq!(q.apply(1, f(4097, 1, 2, 3), &mut out), FULL);
        assert_eq!(q.apply(5, f(0, 0, 0, 0), &mut out), 4096);
        assert_eq!(q.apply(2, f(1, 1, 0, 0), &mut out), 1);
        assert_eq!(q.apply(1, f(4097, 1, 2, 3), &mut out), 0);
        assert_eq!(q.apply(5, f(0, 0, 0, 0), &mut out), 4096);
        assert_eq!(out[0], 2);
        assert_eq!(out[4095], 4097);
    }
}
