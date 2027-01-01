"""Actual Rust-owned recovery metadata-file replacement, fixture only.

The original stopped-profile executor retains its explicit authority, lock,
raw snapshot/Chart DB verification, domain validation and SQLite mutations.
Only five existing recovery metadata files may be replaced through the
inherited private platform directory fd. No arbitrary paths or user profile.
"""
from __future__ import annotations
import hashlib
import os
from pathlib import Path
import stat

import orjson

from host.native_dirty_save import durable_bytes
from native_recovery_rust_adapter import canonical, sealed_run, verified_binary, ENGINE

PERSIST_ENGINE="TALYX_NATIVE_RECOVERY_PERSISTENCE"
PERSIST_BINARY="TALYX_NATIVE_PERSIST_BINARY"
PERSIST_SHA="TALYX_NATIVE_PERSIST_BINARY_SHA256"
MAX_FILE=64*1024*1024
ALLOWED=frozenset(("native-dirty-save-fixture.json","native-save-fence.json",
    "native-dirty-save-decision.json","recovery-fixture-plan.json","release-fixture-history.json"))

def image(raw):
    return {"length":len(raw),"sha256":hashlib.sha256(raw).hexdigest()}

def check_persistence_fixture(root,lock):
    engine=os.environ.get(PERSIST_ENGINE)
    if engine is None:return False
    if engine!="rust" or os.environ.get(ENGINE)!="rust":
        raise ValueError("Explicit Rust decision and persistence fixture required; no fallback")
    verified_binary(PERSIST_BINARY,PERSIST_SHA)
    from host.instance import HELD
    resolved=Path(root).resolve()
    lock_fd=getattr(lock,"_lock_fd",None)
    if (lock is None or lock.root!=resolved or lock.name not in HELD
            or type(lock_fd) is not int or lock_fd<3):
        raise ValueError("Actual held original profile lock required")
    a=os.fstat(lock_fd);b=os.lstat(resolved/"host/host.lock")
    if not stat.S_ISREG(a.st_mode) or not stat.S_ISREG(b.st_mode) or (a.st_dev,a.st_ino)!=(b.st_dev,b.st_ino):
        raise ValueError("Original profile lock fd identity changed")
    return True

def private_root(root):
    root=Path(root).resolve()
    if (os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR")!="yes"
            or root.name!="data" or root.parent.parent!=Path("/tmp").resolve()
            or not root.parent.name.startswith("talyx-native-dirty-recovery-")
            or root.parent.stat().st_uid!=os.getuid()
            or stat.S_IMODE(root.parent.stat().st_mode)!=0o700):
        raise ValueError("Not an exact disposable recovery root")
    return root

def private_platform_fd(root,relative):
    root=private_root(root)
    relative=Path(relative)
    if (len(relative.parts)!=2 or relative.parts[0]!="platform"
            or relative.name not in ALLOWED):
        raise ValueError("Not an exact disposable recovery platform file")
    fd=os.open(root/"platform",os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW|os.O_CLOEXEC)
    try:
        st=os.fstat(fd)
        if not stat.S_ISDIR(st.st_mode) or st.st_uid!=os.getuid():
            raise ValueError("Invalid owned platform directory")
        return fd,relative.name
    except BaseException:
        os.close(fd);raise

def frame(fd,lock_fd,name,old,new,hold=None):
    if not isinstance(new,bytes) or not 0<len(new)<=MAX_FILE:
        raise ValueError("Invalid bounded recovery bytes")
    if old is not None and (not isinstance(old,bytes) or not 0<len(old)<=MAX_FILE):
        raise ValueError("Invalid exact old recovery bytes")
    return canonical({"version":1,"directoryFd":fd,"lockFd":lock_fd,"name":name,
        "expectedOld":None if old is None else image(old),"newImage":image(new),"hold":hold})+b"\n"+new

def persisted_bytes(fd,name,length):
    target=os.open(name,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK|os.O_CLOEXEC,dir_fd=fd)
    with os.fdopen(target,"rb") as stream:
        st=os.fstat(stream.fileno())
        if not stat.S_ISREG(st.st_mode) or st.st_uid!=os.getuid() or st.st_nlink!=1 or st.st_size!=length:
            raise ValueError("Rust persisted target identity differs")
        return stream.read(length+1)

def persist_fixture(root,relative,data,expected_old,lock):
    """Replace the exact original domain bytes, never calculate a new intent.

    Without explicit Rust persistence the original Python implementation is
    invoked as before. With it, no Python writer, retry, or fallback occurs.
    The original authorized caller supplies the validated expected old bytes.
    """
    if not check_persistence_fixture(root,lock):
        durable_bytes(Path(root)/relative,data);return
    binary,digest=verified_binary(PERSIST_BINARY,PERSIST_SHA)
    fd,name=private_platform_fd(root,relative)
    try:
        raw=frame(fd,lock._lock_fd,name,expected_old,data)
        request_sha=hashlib.sha256(raw).hexdigest()
        result=sealed_run(binary,raw,extra_fds=(fd,lock._lock_fd),timeout=10)
        if result.returncode or not 0<len(result.stdout)<=1024:
            raise ValueError("Rust recovery persistence refused or unacknowledged; no fallback")
        try:out=orjson.loads(result.stdout)
        except ValueError as exc:raise ValueError("Malformed Rust persistence response") from exc
        if (not isinstance(out,dict) or set(out)!={"version","requestSha256","image"}
                or type(out["version"]) is not int or out["version"]!=1
                or out["requestSha256"]!=request_sha or out["image"]!=image(data)
                or persisted_bytes(fd,name,len(data))!=data):
            raise ValueError("Rust persistence acknowledgement/readback differs; no retry")
        print("FIXTURE_RUST_PERSIST",canonical({
            "binarySha256":digest,"requestSha256":request_sha,"name":name,
            "expectedOld":None if expected_old is None else image(expected_old),
            "newImage":image(data)}).decode(),flush=True)
    finally:os.close(fd)
