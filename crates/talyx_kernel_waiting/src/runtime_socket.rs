//! Exact owner + registered module generation; existing Socket core is reused.
use super::{framing::socket::*, runtime::Runtime};
use std::ffi::c_void;

#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_socket_abi() -> u32 {
    1
}

/// Consumes fd even on rejection. Pending registered module only, once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_socket_adopt(h: *mut c_void, key: u64, fd: i32) -> i32 {
    let Some(s) = (unsafe { Socket::adopt(fd) }) else {
        return -1;
    };
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.sockets.contains_key(&key)
        || !r.budget_adopt()
        || !r.receive_adopt()
        || !r.registry.claim_socket(key)
    {
        return -1;
    }
    let mut s = Box::new(s);
    if unsafe { talyx_socket_bind_generation((&mut *s as *mut Socket).cast(), key) } != 0 {
        return -1;
    }
    r.sockets.insert(key, s);
    if let Some(evidence) = &mut r.retirement_lifecycle {
        evidence.adopted(key);
    }
    0
}

/// Owner-only current generation I/O; retiring generations can only free.
unsafe fn current(h: *mut c_void, key: u64) -> *mut c_void {
    if h.is_null() {
        return std::ptr::null_mut();
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if !r.registry.active_exact(key) {
        return std::ptr::null_mut();
    }
    r.sockets
        .get_mut(&key)
        .map_or(std::ptr::null_mut(), |s| (&mut **s as *mut Socket).cast())
}
macro_rules! forward {
    ($new:ident,$old:ident $(,$arg:ident:$ty:ty)*) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $new(h:*mut c_void,key:u64 $(,$arg:$ty)*) -> i32 {
            unsafe {$old(current(h,key) $(,$arg)*)}
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_socket_recv(h: *mut c_void, key: u64) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    if r.receive_budget.is_none() {
        return unsafe { talyx_socket_recv(current(h, key)) };
    }
    if !r.registry.active_exact(key) {
        return -1;
    }
    let Some(limit) = r.receive_allowance(key) else {
        return -1;
    };
    let Some(socket) = r.sockets.get_mut(&key) else {
        return -1;
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        socket.recv_bounded(Some(limit))
    }))
    .unwrap_or(-1)
}
forward!(talyx_runtime_socket_peek,talyx_socket_peek,out:*mut u32);
/// Selected experimental combined read status; same existing peek and
/// counts, one exact authenticated owner lookup and FFI crossing.
/// No recv/take/pump, no additional bytes accepted, no state cache.
#[unsafe(no_mangle)]
pub extern "C" fn talyx_runtime_socket_peek_counts_abi() -> u32 {
    1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_socket_peek_counts(
    h: *mut c_void,
    key: u64,
    out: *mut u32,
    n: usize,
) -> i32 {
    if out.is_null() || n != 5 {
        return -1;
    }
    let socket = unsafe { current(h, key) };
    let mut lengths = [0u32; 2];
    let status = unsafe { talyx_socket_peek(socket, lengths.as_mut_ptr()) };
    if status != 0 && status != 1 {
        return status;
    }
    let mut counts = [0u32; 3];
    let count_status = unsafe { talyx_socket_counts(socket, counts.as_mut_ptr()) };
    if count_status != 0 {
        return count_status;
    }
    // Publish only after both existing checks succeeded, even on
    // incomplete status (zero lengths) and no partial error receipt.
    let row = [lengths[0], lengths[1], counts[0], counts[1], counts[2]];
    unsafe { std::ptr::copy_nonoverlapping(row.as_ptr(), out, row.len()) };
    status
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_socket_take(
    h: *mut c_void,
    key: u64,
    out: *mut u8,
    n: usize,
) -> i32 {
    let status = unsafe { talyx_socket_take(current(h, key), out, n) };
    if status == 0 {
        let r = unsafe { &mut *h.cast::<Runtime>() };
        if let Some(b) = r.receive_budget {
            r.sockets
                .get_mut(&key)
                .expect("current socket")
                .release_empty_decoder(b.headroom as usize);
        }
    }
    status
}
// Raw original forwarding/control also counts. New aggregate refusal is
// nonmutating; original per-socket overflow/invalid failure remains unchanged.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_socket_enqueue(
    h: *mut c_void,
    key: u64,
    head: *const u8,
    a: usize,
    body: *const u8,
    b: usize,
) -> i32 {
    let socket = unsafe { current(h, key) };
    if !socket.is_null() {
        let r = unsafe { &*h.cast::<Runtime>() };
        // Preserve old argument validation and local overflow precedence.
        if !head.is_null()
            && a > 0
            && a <= 1024 * 1024
            && b <= 16 * 1024 * 1024
            && (b == 0 || !body.is_null())
        {
            let s = r.sockets.get(&key).expect("exact current socket");
            if s.versioned_snapshot().is_some()
                && !s.frame_full(8 + a + b)
                && !r.budget_allows(key, (8 + a + b) as u64)
            {
                return AGGREGATE_FULL;
            }
        }
    }
    unsafe { talyx_socket_enqueue(current(h, key), head, a, body, b) }
}
forward!(talyx_runtime_socket_pump, talyx_socket_pump);
forward!(talyx_runtime_socket_counts,talyx_socket_counts,out:*mut u32);
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_socket_count(h: *mut c_void) -> i32 {
    if h.is_null() {
        return -1;
    }
    unsafe { (&*h.cast::<Runtime>()).sockets.len() as i32 }
}
/// Lookup does not depend on registry activity: original selector is already
/// unregistered; exact retired owner can drop only its own socket.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_runtime_socket_free(h: *mut c_void, key: u64) -> i32 {
    if h.is_null() {
        return -1;
    }
    let r = unsafe { &mut *h.cast::<Runtime>() };
    let Some(socket) = r.sockets.remove(&key) else {
        return -1;
    };
    drop(socket);
    if let Some(evidence) = &mut r.retirement_lifecycle {
        evidence.dropped(key);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{talyx_runtime_free, talyx_runtime_new, talyx_runtime_registry_apply};
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        os::fd::IntoRawFd,
        time::Duration,
    };
    fn pair() -> (i32, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        p.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        (l.accept().unwrap().0.into_raw_fd(), p)
    }
    #[test]
    fn combined_read_status_exact_unchanged_counts_fragment_and_foreign_refusal() {
        unsafe {
            let a = talyx_runtime_new();
            let b = talyx_runtime_new();
            let slot = talyx_runtime_registry_apply(a, 1, 0, 0) as u64;
            let key = talyx_runtime_registry_apply(a, 2, slot, 1) as u64;
            let (fd, mut peer) = pair();
            assert_eq!(talyx_runtime_socket_adopt(a, key, fd), 0);
            assert_eq!(talyx_runtime_registry_apply(a, 3, key, slot), 0);
            let mut out = [u32::MAX; 5];
            assert_eq!(
                talyx_runtime_socket_peek_counts(b, key, out.as_mut_ptr(), 5),
                -1
            );
            assert_eq!(out, [u32::MAX; 5]);
            assert_eq!(
                talyx_runtime_socket_peek_counts(a, key, out.as_mut_ptr(), 4),
                -1
            );
            assert_eq!(out, [u32::MAX; 5]);
            assert_eq!(
                talyx_runtime_socket_peek_counts(a, key, out.as_mut_ptr(), 5),
                0
            );
            assert_eq!(out, [0; 5]);
            // Genuine queued outbound body and fragmented inbound prefix.
            assert_eq!(
                talyx_runtime_socket_enqueue(a, key, b"{}".as_ptr(), 2, b"Q".as_ptr(), 1),
                0
            );
            peer.write_all(&[2, 0, 0, 0, 3]).unwrap();
            let mut seen = 0;
            for _ in 0..100 {
                seen = talyx_runtime_socket_recv(a, key);
                if seen > 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(seen, 5);
            assert_eq!(
                talyx_runtime_socket_peek_counts(a, key, out.as_mut_ptr(), 5),
                0
            );
            assert_eq!(out, [0, 0, 5, 11, 11]);
            // Complete the body and append another complete frame together.
            peer.write_all(&[
                0, 0, 0, b'{', b'}', b'a', b'b', b'c', 2, 0, 0, 0, 0, 0, 0, 0, b'{', b'}',
            ])
            .unwrap();
            let mut status = 0;
            for _ in 0..100 {
                let got = talyx_runtime_socket_recv(a, key);
                assert!(got >= 0);
                status = talyx_runtime_socket_peek_counts(a, key, out.as_mut_ptr(), 5);
                if status == 1 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(status, 1);
            let mut old_len = [0; 2];
            let mut old_counts = [0; 3];
            assert_eq!(talyx_runtime_socket_peek(a, key, old_len.as_mut_ptr()), 1);
            assert_eq!(
                talyx_runtime_socket_counts(a, key, old_counts.as_mut_ptr()),
                0
            );
            assert_eq!(out[..2], old_len);
            assert_eq!(out[2..], old_counts);
            assert_eq!(out[..2], [2, 3]);
            let mut body = [0u8; 5];
            let pending = out[2];
            assert_eq!(talyx_runtime_socket_take(a, key, body.as_mut_ptr(), 5), 0);
            assert_eq!(&body, b"{}abc");
            assert_eq!(
                talyx_runtime_socket_counts(a, key, old_counts.as_mut_ptr()),
                0
            );
            assert_eq!(pending - old_counts[0], 13);
            assert_eq!(old_counts[1..], [11, 11]);
            assert_eq!(talyx_runtime_socket_pump(a, key), 0);
            let mut delivered = [0u8; 11];
            peer.read_exact(&mut delivered).unwrap();
            assert_eq!(&delivered[8..], b"{}Q");
            // Exact retired generation cannot query or alter fresh socket.
            assert_eq!(talyx_runtime_registry_apply(a, 5, key, slot), 0);
            out = [u32::MAX; 5];
            assert_eq!(
                talyx_runtime_socket_peek_counts(a, key, out.as_mut_ptr(), 5),
                -1
            );
            assert_eq!(out, [u32::MAX; 5]);
            assert_eq!(talyx_runtime_socket_free(a, key), 0);
            let fresh = talyx_runtime_registry_apply(a, 2, slot, 1) as u64;
            let (fd, _) = pair();
            assert_eq!(talyx_runtime_socket_adopt(a, fresh, fd), 0);
            assert_eq!(talyx_runtime_registry_apply(a, 3, fresh, slot), 0);
            assert_eq!(
                talyx_runtime_socket_peek_counts(a, key, out.as_mut_ptr(), 5),
                -1
            );
            assert_eq!(out, [u32::MAX; 5]);
            assert_eq!(
                talyx_runtime_socket_peek_counts(a, fresh, out.as_mut_ptr(), 5),
                0
            );
            assert_eq!(out, [0; 5]);
            assert_eq!(talyx_runtime_registry_apply(a, 5, fresh, slot), 0);
            assert_eq!(talyx_runtime_socket_free(a, fresh), 0);
            talyx_runtime_free(a);
            talyx_runtime_free(b);
        }
    }
    #[test]
    fn exact_ownership_single_adoption_retirement_and_fresh_generation() {
        unsafe {
            let a = talyx_runtime_new();
            let b = talyx_runtime_new();
            let slot = talyx_runtime_registry_apply(a, 1, 0, 0) as u64;
            let old = talyx_runtime_registry_apply(a, 2, slot, 1) as u64;
            let (fd, mut peer) = pair();
            assert_eq!(talyx_runtime_socket_adopt(a, old, fd), 0);
            assert_eq!(talyx_runtime_socket_count(a), 1);
            assert_eq!(talyx_runtime_socket_recv(b, old), -1);
            let (fd, mut wrong) = pair();
            assert_eq!(talyx_runtime_socket_adopt(b, old, fd), -1);
            assert_eq!(wrong.read(&mut [0]).unwrap(), 0);
            let (fd, mut duplicate) = pair();
            assert_eq!(talyx_runtime_socket_adopt(a, old, fd), -1);
            assert_eq!(duplicate.read(&mut [0]).unwrap(), 0);
            assert_eq!(talyx_runtime_registry_apply(a, 3, old, slot), 0);
            peer.write_all(&[2, 0, 0, 0, 0, 0, 0, 0, b'{', b'}'])
                .unwrap();
            let mut received = false;
            for _ in 0..100 {
                if talyx_runtime_socket_recv(a, old) > 0 {
                    received = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(received);
            let mut lengths = [0; 2];
            assert_eq!(talyx_runtime_socket_peek(a, old, lengths.as_mut_ptr()), 1);
            assert_eq!(lengths, [2, 0]);
            assert_eq!(talyx_runtime_socket_free(a, old), 0);
            assert_eq!(talyx_runtime_socket_free(a, old), -1);
            let (fd, mut duplicate) = pair();
            assert_eq!(talyx_runtime_socket_adopt(a, old, fd), -1);
            assert_eq!(duplicate.read(&mut [0]).unwrap(), 0);
            assert_eq!(talyx_runtime_registry_apply(a, 5, old, slot), 0);
            let fresh = talyx_runtime_registry_apply(a, 2, slot, 1) as u64;
            let (fd, mut fresh_peer) = pair();
            assert_eq!(talyx_runtime_socket_adopt(a, fresh, fd), 0);
            assert_eq!(talyx_runtime_socket_recv(a, old), -1);
            assert_eq!(talyx_runtime_registry_apply(a, 5, fresh, slot), 0);
            assert_eq!(talyx_runtime_socket_recv(a, fresh), -1);
            assert_eq!(talyx_runtime_socket_free(a, fresh), 0);
            assert_eq!(fresh_peer.read(&mut [0]).unwrap(), 0);
            assert_eq!(talyx_runtime_socket_count(a), 0);
            talyx_runtime_free(a);
            talyx_runtime_free(b);
        }
    }
}
