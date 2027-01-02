//! Private scalar ABI: opaque ephemeral tickets only; never endpoints,
//! module names, caller identities, capability, request or response bytes.
use std::panic::{AssertUnwindSafe, catch_unwind};

const LIMIT: usize = 1000;
const BAD: i32 = -1;
const FULL: i32 = -2;
const BYTE_FULL: i32 = -3;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fact {
    ticket: u64,
    provider: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    charge: [u64; 3],
}
impl Fact {
    fn same_identity(&self, other: &Self) -> bool {
        (
            self.ticket,
            self.provider,
            self.origin,
            self.request,
            self.kind,
            self.deadline,
        ) == (
            other.ticket,
            other.provider,
            other.origin,
            other.request,
            other.kind,
            other.deadline,
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WaitingBudget {
    limit: u64,
    per_origin: u64,
    per_ticket: u64,
}
#[derive(Default, Clone, PartialEq, Eq)]
struct Waiting {
    rows: Vec<Fact>,
    high: u64,
    budget: Option<WaitingBudget>,
}
impl Waiting {
    /// Diagnostic live rows, reserved vector element bytes and monotonic high.
    pub(crate) fn resources(&self) -> [u64; 3] {
        [
            self.rows.len() as u64,
            (self.rows.capacity() * std::mem::size_of::<Fact>()) as u64,
            self.high,
        ]
    }

    fn admit(&mut self, key: Fact, selected: bool) -> i32 {
        if self.budget.is_some() != selected || (!selected && key.charge != [0; 3]) {
            return BAD;
        }
        if key.ticket <= self.high
            || key.provider == 0
            || key.origin == 0
            || key.request == 0
            || !matches!(key.kind, 1 | 2)
            || key.deadline == 0
        {
            return BAD;
        }
        if self.rows.len() >= LIMIT {
            return FULL;
        }
        if let Some(b) = self.budget {
            let sum = |row: &Fact| row.charge.iter().try_fold(0u64, |a, n| a.checked_add(*n));
            let Some(charge) = sum(&key) else {
                return BAD;
            };
            let Some(total) = self
                .rows
                .iter()
                .try_fold(0u64, |a, row| a.checked_add(sum(row)?))
            else {
                return BAD;
            };
            let Some(origin) = self
                .rows
                .iter()
                .filter(|x| x.origin == key.origin)
                .try_fold(0u64, |a, row| a.checked_add(sum(row)?))
            else {
                return BAD;
            };
            if charge > b.per_ticket
                || total.checked_add(charge).is_none_or(|n| n > b.limit)
                || origin.checked_add(charge).is_none_or(|n| n > b.per_origin)
            {
                return BYTE_FULL;
            }
        }
        self.high = key.ticket;
        self.rows.push(key);
        0
    }
    fn apply(&mut self, op: u32, key: Fact, out: &mut [u64; LIMIT]) -> i32 {
        match op {
            1 => self.admit(key, false),
            2..=4 => {
                if (op == 2 && key.provider == 0)
                    || (op == 3
                        && (key.origin == 0 || (key.request != 0 && !matches!(key.kind, 1 | 2))))
                    || (op == 4 && (key.ticket == 0 || key.deadline == 0))
                {
                    return BAD;
                }
                let mut n = 0;
                self.rows.retain(|row| {
                    let matched = match op {
                        2 => row.provider == key.provider,
                        3 => {
                            row.origin == key.origin
                                && (key.request == 0
                                    || (row.request == key.request && row.kind == key.kind))
                        }
                        4 => row.ticket == key.ticket && row.deadline <= key.deadline,
                        _ => false,
                    };
                    if matched {
                        out[n] = row.ticket;
                        n += 1;
                    }
                    !matched
                });
                n as i32
            }
            6 => {
                // Exact full waiting record removal; used only after a
                // selected promotion refusal. Never select by ticket alone.
                if let Some(i) = self.rows.iter().position(|r| r.same_identity(&key)) {
                    out[0] = self.rows.remove(i).ticket;
                    1
                } else {
                    0
                }
            }
            5 => {
                for (x, row) in out.iter_mut().zip(&self.rows) {
                    *x = row.ticket;
                }
                self.rows.len() as i32
            }
            _ => BAD,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn talyx_waiting_abi() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn talyx_waiting_new() -> *mut std::ffi::c_void {
    Box::into_raw(Box::new(Waiting::default())).cast()
}

/// Synchronous, non-reentrant private Host-thread ABI. The caller owns
/// a live exact handle and writable [u64;1000] buffer; no pointers to
/// Python objects or payloads. Unwind is contained and Host poisons on error.
/// # Safety
/// Handle and output must be valid distinct allocations owned by caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_waiting_apply(
    handle: *mut std::ffi::c_void,
    op: u32,
    ticket: u64,
    provider: u64,
    origin: u64,
    request: u64,
    kind: u64,
    deadline: u64,
    out: *mut u64,
    capacity: u32,
) -> i32 {
    if handle.is_null() || out.is_null() || capacity as usize != LIMIT {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        // Private caller allocates the fixed array and owns handle.
        let state = unsafe { &mut *handle.cast::<Waiting>() };
        let out = unsafe { &mut *out.cast::<[u64; LIMIT]>() };
        state.apply(
            op,
            Fact {
                ticket,
                provider,
                origin,
                request,
                kind,
                deadline,
                charge: [0; 3],
            },
            out,
        )
    }))
    .unwrap_or(BAD)
}

/// # Safety
/// The exact live handle is consumed once, with no active calls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_waiting_free(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle.cast::<Waiting>()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fact(
        ticket: u64,
        provider: u64,
        origin: u64,
        request: u64,
        kind: u64,
        deadline: u64,
    ) -> Fact {
        Fact {
            ticket,
            provider,
            origin,
            request,
            kind,
            deadline,
            charge: [0; 3],
        }
    }
    #[test]
    fn ordered_provider_origin_and_exact_expiry() {
        let mut q = Waiting::default();
        let mut out = [0; LIMIT];
        for f in [
            fact(1, 2, 3, 4, 1, 300),
            fact(2, 7, 3, 4, 2, 301),
            fact(3, 2, 8, 4, 1, 302),
        ] {
            assert_eq!(q.apply(1, f, &mut out), 0);
        }
        assert_eq!(q.apply(3, fact(0, 0, 3, 4, 2, 0), &mut out), 1);
        assert_eq!(out[0], 2);
        assert_eq!(q.apply(4, fact(1, 0, 0, 0, 0, 299), &mut out), 0);
        assert_eq!(q.apply(2, fact(0, 2, 0, 0, 0, 0), &mut out), 2);
        assert_eq!(&out[..2], &[1, 3]);
        assert_eq!(q.apply(4, fact(1, 0, 0, 0, 0, 300), &mut out), 0);
        assert_eq!(q.apply(1, fact(3, 2, 8, 4, 1, 302), &mut out), BAD);
        assert_eq!(q.apply(1, fact(4, 2, 8, 4, 1, 302), &mut out), 0);
        assert_eq!(q.apply(4, fact(4, 0, 0, 0, 0, 302), &mut out), 1);
        assert_eq!(out[0], 4);
    }
    #[test]
    fn exact_global_capacity_and_origin_all() {
        let mut q = Waiting::default();
        let mut out = [0; LIMIT];
        for i in 1..=LIMIT as u64 {
            assert_eq!(q.apply(1, fact(i, 2, 3, 4, 1, 300), &mut out), 0);
        }
        assert_eq!(q.apply(1, fact(1001, 7, 9, 4, 2, 300), &mut out), FULL);
        assert_eq!(q.apply(5, fact(0, 0, 0, 0, 0, 0), &mut out), 1000);
        assert_eq!(q.apply(3, fact(0, 0, 3, 0, 0, 0), &mut out), 1000);
        assert_eq!(out[0], 1);
        assert_eq!(out[999], 1000);
        assert_eq!(q.apply(1, fact(1001, 7, 9, 4, 2, 300), &mut out), 0);
    }
}

mod calls;

mod streams;

mod events;

mod framing;

mod registry;

mod retirement;
mod retirement_lifecycle;
mod retirement_receipt;

mod runtime;

mod promotion;

mod runtime_socket;

mod runtime_send;

mod recorded_send;

mod budget;
mod receive_budget;
mod waiting_budget;
