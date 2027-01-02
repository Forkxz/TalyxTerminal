"""Private fixed original Host records owner; no external ABI or paths."""
from __future__ import annotations

import ctypes
import json
import os
import shutil
import sqlite3
import subprocess
from pathlib import Path
from threading import RLock
import orjson
from host.native_host_settings import hash_file

ABI = 1
LIMIT = 32 * 1024 * 1024

def freeze(root, profile):
    crate = root / "crates/talyx_host_records"
    subprocess.run(["cargo", "build", "--release", "--locked", "--offline", "-j", "1"], cwd=crate, check=True)
    source = Path(os.environ.get("CARGO_TARGET_DIR", str(crate/"target"))).resolve()/"release/libtalyx_host_records.so"
    target = profile/"native-host-records.so"
    manifest = {"abi": ABI, "binarySha256": hash_file(source), "lockSha256": hash_file(crate/"Cargo.lock")}
    shutil.copy2(source, target)
    if hash_file(target) != manifest["binarySha256"]:
        raise RuntimeError("Native Host records artifact changed")
    (profile/"native-host-records.json").write_text(json.dumps(manifest))
    return manifest

class NativeRecords:
    def __init__(self, profile, instance):
        self.profile, self.instance = profile, instance
        self.handle = None
        self.bound = False
        self.guards = [RLock(), RLock()]
        self.counts = {}
        self.manifest = json.loads((profile/"native-host-records.json").read_text())
        path = profile/"native-host-records.so"
        if self.manifest["abi"] != ABI or hash_file(path) != self.manifest["binarySha256"]:
            raise RuntimeError("Native Host records artifact identity changed")
        self.lib = ctypes.CDLL(str(path))
        P, I, N, S, U = ctypes.c_void_p, ctypes.c_int, ctypes.c_size_t, ctypes.c_int64, ctypes.c_uint32
        def sig(name, args, result):
            fn = getattr(self.lib, "talyx_host_records_"+name)
            fn.argtypes, fn.restype = args, result
            return fn
        if sig("abi", [], U)() != ABI:
            raise RuntimeError("Native Host records ABI mismatch")
        self._open = sig("open", [I,I], P)
        self._close = sig("close", [P], None)
        self._call = sig("call", [P,U,P,N,P,N], S)
    def bind(self, path):
        if self.bound or path != self.profile/"host-data/platform/calls" or self.instance._lock_fd is None:
            raise RuntimeError("Native Host records wrong/repeated owner")
        path.mkdir(parents=True, exist_ok=True)
        fd = os.open(path, os.O_DIRECTORY|os.O_RDONLY|os.O_NOFOLLOW|os.O_CLOEXEC)
        try:
            self.handle = self._open(fd, self.instance._lock_fd)
        finally:
            os.close(fd)
        if not self.handle:
            raise RuntimeError("Native Host records owner refused")
        self.bound = True
        return self
    def call(self, op, *, db=False, **kwargs):
        domain = int(db)
        with self.guards[domain]:
            if not self.handle:
                raise RuntimeError("Native Host records retired")
            data = orjson.dumps({"op": op, **kwargs})
            if len(data) > LIMIT:
                raise ValueError("Native Host records input exceeds selected bound")
            buf = ctypes.create_string_buffer(LIMIT)
            n = self._call(self.handle, domain, data, len(data), buf, LIMIT)
            if n < 0:
                if db:
                    raise sqlite3.OperationalError(f"Native Host call record database refused ({-n})")
                raise RuntimeError(f"Native Host record lifecycle refused ({-n})")
            if not 0 < n <= LIMIT:
                raise RuntimeError("Invalid native Host records receipt")
            self.counts[op] = self.counts.get(op, 0) + 1
            return orjson.loads(ctypes.string_at(buf, n))
    def close(self):
        with self.guards[0], self.guards[1]:
            status = self.call("status") if self.handle else None
            if self.handle:
                self._close(self.handle)
                self.handle = None
            (self.profile/"native-host-records-proof.json").write_text(json.dumps({
                **self.manifest, "pid": os.getpid(), "exactOriginalLockAndRoot": self.bound,
                "closed": self.handle is None, "status": status, "operations": self.counts
            }))
            if status is not None and status["open"] != 0:
                raise RuntimeError("Native Host records closed with open calls")
