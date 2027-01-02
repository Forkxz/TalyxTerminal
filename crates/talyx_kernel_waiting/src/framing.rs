//! Original module IPC frame boundaries, no JSON/authority/body parsing.
//! In-process, one authenticated connection per decoder. No socket API.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;
const HEAD: usize = 1024 * 1024;
const BODY: usize = 16 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;
const HEADER: usize = 8;
pub(crate) const BUFFER: usize = HEADER + HEAD + BODY + CHUNK;
pub(crate) const RECEIVE_FULL: i32 = -8;
const BAD: i32 = -1;
const OVERSIZE: i32 = -2;
const TRUNCATED: i32 = -3;

#[derive(Default)]
struct Decoder {
    buf: Vec<u8>,
    offset: usize,
    poison: i32,
}
impl Decoder {
    fn pending(&self) -> usize {
        self.buf.len() - self.offset
    }
    fn fail(&mut self, code: i32) -> i32 {
        self.poison = code;
        self.buf.clear();
        self.offset = 0;
        code
    }
    fn peek(&mut self) -> Result<Option<(usize, usize)>, i32> {
        if self.poison != 0 {
            return Err(self.poison);
        }
        let raw = &self.buf[self.offset..];
        if raw.len() < HEADER {
            return Ok(None);
        }
        let h = u32::from_le_bytes(raw[..4].try_into().unwrap()) as usize;
        let b = u32::from_le_bytes(raw[4..HEADER].try_into().unwrap()) as usize;
        if h == 0 {
            return Err(self.fail(BAD));
        }
        if h > HEAD || b > BODY {
            return Err(self.fail(OVERSIZE));
        }
        if raw.len() < HEADER + h + b {
            return Ok(None);
        }
        Ok(Some((h, b)))
    }
    fn feed(&mut self, data: &[u8]) -> i32 {
        self.feed_bounded(data, None)
    }
    fn feed_bounded(&mut self, data: &[u8], limit: Option<usize>) -> i32 {
        if self.poison != 0 {
            return self.poison;
        }
        if data.is_empty() || data.len() > CHUNK {
            return self.fail(BAD);
        }
        match self.peek() {
            Ok(None) => {}
            Ok(Some(_)) => return self.fail(BAD),
            Err(code) => return code,
        }
        if self.pending() + data.len() > BUFFER {
            return self.fail(OVERSIZE);
        }
        if self.offset > 0 {
            self.buf.drain(..self.offset);
            self.offset = 0;
        }
        let required = self.buf.len() + data.len();
        if let Some(cap) = limit {
            if required > cap || self.buf.capacity() > cap {
                return self.fail(RECEIVE_FULL);
            }
        }
        if required > self.buf.capacity() {
            let target = required.max(self.buf.capacity().saturating_mul(2).max(CHUNK).min(BUFFER));
            let target = limit.map_or(target, |cap| target.min(cap));
            if self.buf.try_reserve_exact(target - self.buf.len()).is_err() {
                return self.fail(BAD);
            }
        }
        // Global allocator may reserve more physical memory than requested.
        // The public Vec logical capacity is the budgeted resource. Refuse
        // any unexpected excess without publishing a decoded frame.
        if limit.is_some_and(|cap| self.buf.capacity() > cap) {
            self.buf = Vec::new();
            return self.fail(RECEIVE_FULL);
        }
        self.buf.extend_from_slice(data);
        match self.peek() {
            Err(code) => code,
            _ => 0,
        }
    }
    fn take(&mut self, out: &mut [u8]) -> i32 {
        let (h, b) = match self.peek() {
            Ok(Some(pair)) => pair,
            Ok(None) => return self.fail(BAD),
            Err(code) => return code,
        };
        if out.len() != h + b {
            return self.fail(BAD);
        }
        let at = self.offset + HEADER;
        out.copy_from_slice(&self.buf[at..at + h + b]);
        self.offset = at + h + b;
        if self.offset == self.buf.len() {
            self.buf.clear();
            self.offset = 0;
        }
        0
    }
    fn finish(&mut self) -> i32 {
        if self.poison != 0 {
            return self.poison;
        }
        if self.pending() == 0 {
            0
        } else {
            self.fail(TRUNCATED)
        }
    }
}
fn encode(head: &[u8], body: &[u8], out: &mut [u8]) -> i32 {
    if head.is_empty() {
        return BAD;
    }
    if head.len() > HEAD || body.len() > BODY {
        return OVERSIZE;
    }
    if out.len() != HEADER + head.len() + body.len() {
        return BAD;
    }
    out[..4].copy_from_slice(&(head.len() as u32).to_le_bytes());
    out[4..HEADER].copy_from_slice(&(body.len() as u32).to_le_bytes());
    out[HEADER..HEADER + head.len()].copy_from_slice(head);
    out[HEADER + head.len()..].copy_from_slice(body);
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_framing_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_framing_new() -> *mut std::ffi::c_void {
    Box::into_raw(Box::new(Decoder::default())).cast()
}

/// # Safety
/// Private live handle, exact readable input allocation of len bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_framing_feed(
    handle: *mut std::ffi::c_void,
    data: *const u8,
    len: usize,
) -> i32 {
    if handle.is_null() || data.is_null() || len == 0 || len > CHUNK {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let state = unsafe { &mut *handle.cast::<Decoder>() };
        state.feed(unsafe { slice::from_raw_parts(data, len) })
    }))
    .unwrap_or(BAD)
}
/// # Safety
/// Private live handle and distinct writable [u32;2].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_framing_peek(handle: *mut std::ffi::c_void, out: *mut u32) -> i32 {
    if handle.is_null() || out.is_null() {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let state = unsafe { &mut *handle.cast::<Decoder>() };
        match state.peek() {
            Ok(Some((h, b))) => {
                unsafe {
                    *out = h as u32;
                    *out.add(1) = b as u32;
                }
                1
            }
            Ok(None) => 0,
            Err(code) => code,
        }
    }))
    .unwrap_or(BAD)
}
/// # Safety
/// Private live handle and exact writable output allocation of len bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_framing_take(
    handle: *mut std::ffi::c_void,
    out: *mut u8,
    len: usize,
) -> i32 {
    if handle.is_null() || out.is_null() || len == 0 || len > HEAD + BODY {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let state = unsafe { &mut *handle.cast::<Decoder>() };
        state.take(unsafe { slice::from_raw_parts_mut(out, len) })
    }))
    .unwrap_or(BAD)
}
/// # Safety
/// Private live handle, owner thread only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_framing_pending(handle: *mut std::ffi::c_void) -> i64 {
    if handle.is_null() {
        return -1;
    }
    let state = unsafe { &*handle.cast::<Decoder>() };
    if state.poison != 0 {
        return -1;
    }
    state.pending() as i64
}
/// # Safety
/// Private live handle, owner thread only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_framing_finish(handle: *mut std::ffi::c_void) -> i32 {
    if handle.is_null() {
        return BAD;
    }
    let state = unsafe { &mut *handle.cast::<Decoder>() };
    state.finish()
}
/// # Safety
/// Valid live handle and exact disjoint readable head/body and writable output
/// allocations. Zero body length is allowed, no body bytes are read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_framing_encode(
    handle: *mut std::ffi::c_void,
    head: *const u8,
    h: usize,
    body: *const u8,
    b: usize,
    out: *mut u8,
    len: usize,
) -> i32 {
    if handle.is_null()
        || head.is_null()
        || out.is_null()
        || h == 0
        || h > HEAD
        || b > BODY
        || len != HEADER + h + b
        || (b > 0 && body.is_null())
    {
        return BAD;
    }
    catch_unwind(AssertUnwindSafe(|| {
        let state = unsafe { &*handle.cast::<Decoder>() };
        if state.poison != 0 {
            return state.poison;
        }
        let head = unsafe { slice::from_raw_parts(head, h) };
        let body = if b == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(body, b) }
        };
        encode(head, body, unsafe { slice::from_raw_parts_mut(out, len) })
    }))
    .unwrap_or(BAD)
}
/// # Safety
/// Consume exact live handle once, no active call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_framing_free(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        unsafe {
            drop(Box::from_raw(handle.cast::<Decoder>()));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn frame(h: &[u8], b: &[u8]) -> Vec<u8> {
        let mut out = vec![0; 8 + h.len() + b.len()];
        assert_eq!(encode(h, b, &mut out), 0);
        out
    }
    #[test]
    fn fragmentation_and_coalescing_exact() {
        let a = frame(b"{\"t\":\"item\"}", b"\0\xff abc");
        let b = frame(b"{}", b"");
        let mut d = Decoder::default();
        for byte in &a[..a.len() - 1] {
            assert_eq!(d.feed(&[*byte]), 0);
            assert_eq!(d.peek(), Ok(None));
        }
        let mut rest = vec![*a.last().unwrap()];
        rest.extend(&b);
        assert_eq!(d.feed(&rest), 0);
        assert_eq!(d.peek(), Ok(Some((a.len() - 8 - 6, 6))));
        let mut actual = vec![0; a.len() - 8];
        assert_eq!(d.take(&mut actual), 0);
        assert_eq!(actual, &a[8..]);
        assert_eq!(d.peek(), Ok(Some((2, 0))));
        let mut out = [0; 2];
        assert_eq!(d.take(&mut out), 0);
        assert_eq!(&out, b"{}");
        assert_eq!(d.finish(), 0);
        assert_eq!(d.pending(), 0);
    }
    #[test]
    fn exact_maximum_and_truncated_or_oversize() {
        let h = vec![b'x'; HEAD];
        let b = vec![42; BODY];
        let a = frame(&h, &b);
        let mut d = Decoder::default();
        for chunk in a.chunks(CHUNK) {
            assert_eq!(d.feed(chunk), 0);
        }
        assert_eq!(d.peek(), Ok(Some((HEAD, BODY))));
        let mut out = vec![0; HEAD + BODY];
        assert_eq!(d.take(&mut out), 0);
        assert_eq!(&out[..HEAD], &h);
        assert_eq!(&out[HEAD..], &b);
        let mut d = Decoder::default();
        assert_eq!(d.feed(&a[..7]), 0);
        assert_eq!(d.finish(), TRUNCATED);
        assert_eq!(d.feed(&a[7..8]), TRUNCATED);
        let mut d = Decoder::default();
        let mut header = [0; 8];
        header[..4].copy_from_slice(&2u32.to_le_bytes());
        header[4..].copy_from_slice(&((BODY + 1) as u32).to_le_bytes());
        assert_eq!(d.feed(&header), OVERSIZE);
        assert_eq!(d.pending(), 0);
        assert_eq!(d.finish(), OVERSIZE);
        let mut d = Decoder::default();
        header[..4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(d.feed(&header), BAD);
    }
    #[test]
    fn invalid_take_or_feed_cannot_skip_pending_frame() {
        let a = frame(b"{}", b"body");
        let mut d = Decoder::default();
        assert_eq!(d.feed(&a), 0);
        assert_eq!(d.feed(&a), BAD);
        assert_eq!(d.peek(), Err(BAD));
        let mut d = Decoder::default();
        assert_eq!(d.feed(&a), 0);
        let mut out = [0; 1];
        assert_eq!(d.take(&mut out), BAD);
        assert_eq!(d.peek(), Err(BAD));
    }
}

#[cfg(target_os = "linux")]
pub(super) mod socket;

#[cfg(test)]
mod receive_budget_tests {
    use super::*;
    #[test]
    fn receive_growth_exact_capacity_and_no_growth_when_refused() {
        let mut d = Decoder::default();
        let mut raw = vec![b'a'; 3 * CHUNK];
        raw[..4].copy_from_slice(&2u32.to_le_bytes());
        raw[4..8].copy_from_slice(&((3 * CHUNK - HEADER - 2) as u32).to_le_bytes());
        raw[8..10].copy_from_slice(b"{}");
        assert_eq!(d.feed_bounded(&raw[..CHUNK], Some(CHUNK + 100)), 0);
        assert_eq!(d.buf.capacity(), CHUNK);
        assert_eq!(
            d.feed_bounded(&raw[CHUNK..CHUNK + 100], Some(CHUNK + 100)),
            0
        );
        assert_eq!(d.buf.capacity(), CHUNK + 100);
        assert_eq!(d.pending(), CHUNK + 100);
        assert_eq!(
            d.feed_bounded(&raw[CHUNK + 100..CHUNK + 101], Some(CHUNK + 100)),
            RECEIVE_FULL
        );
        assert_eq!(d.buf.capacity(), CHUNK + 100);
        assert_eq!(d.pending(), 0);
        assert_eq!(d.peek(), Err(RECEIVE_FULL));
    }
}
