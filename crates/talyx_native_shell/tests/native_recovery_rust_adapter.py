"""Explicit disposable recovery decision adapter, not a production Host route.

Original locked recovery/release executors still validate authorization,
DirtyIntent, raw rows/snapshot/edit and own all file/SQLite mutations. In the
opt-in Rust run the Rust answer selects the actual action; the original Python
classifier is NOT called as a runtime fallback or second vote. No private
paths, process authorization token, chart document or snapshot bytes are sent.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import re
import stat
import subprocess
import sys

import orjson

from host.native_dirty_recovery import classify as python_classify

ENGINE = "TALYX_NATIVE_RECOVERY_ENGINE"
BINARY = "TALYX_NATIVE_RECOVERY_BINARY"
BINARY_SHA = "TALYX_NATIVE_RECOVERY_BINARY_SHA256"
MAX_REQUEST = 64 * 1024
DECISIONS = frozenset(("abort-unapplied", "compensate-old", "finish-abort-old",
                       "finalize-commit", "retain-commit", "retain-abort", "conflict"))

def canonical(value):
    return orjson.dumps(value, option=orjson.OPT_SORT_KEYS)

def relation(actual, old, new):
    # Original validated DirtyIntent has distinct old/new images. Exact raw
    # equality, not a timestamp, summary, filename or guessed revision.
    if actual == old:
        return "old"
    if actual == new:
        return "new"
    return "conflict"

def encode_marker(marker):
    return marker.encode().decode("utf-8") if marker is not None else None

def request(journal, host, ledger, receipt, snapshot, rows, edit, decision=None, plan=None):
    intent = journal.intent
    intent.validate()
    # Only the exact comparisons and canonical historical marker bytes cross
    # the language boundary. Full dirty/old images stay under original lock.
    return {
        "version": 1,
        "phase": journal.phase,
        "expected": encode_marker(intent.marker()),
        "host": encode_marker(host),
        "ledger": encode_marker(ledger),
        "receipt": encode_marker(receipt),
        "snapshotRelation": relation(snapshot, intent.before_snapshot, intent.after_snapshot),
        "rowsRelation": relation(rows, intent.before_rows, intent.after_rows),
        "editMatches": edit == intent.edit,
        "decision": decision,
        "plan": plan,
    }

def verified_binary(binary_key,sha_key):
    # This is a fixture executor configuration, never an authentication token.
    if os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR") != "yes":
        raise ValueError("Rust recovery requires explicit disposable fixture")
    configured = os.environ.get(binary_key)
    expected = os.environ.get(sha_key, "")
    if not configured or not re.fullmatch(r"[0-9a-f]{64}", expected):
        raise ValueError("Exact Rust recovery executable SHA256 required")
    p = Path(configured)
    if not p.is_absolute() or p.is_symlink():
        raise ValueError("Absolute regular Rust recovery executable required")
    try:
        info = p.stat()
        if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= 32 * 1024 * 1024:
            raise ValueError("Invalid Rust recovery executable")
        raw = p.read_bytes()
    except OSError as exc:
        raise ValueError("Rust recovery executable unavailable") from exc
    if hashlib.sha256(raw).hexdigest() != expected:
        raise ValueError("Rust recovery executable SHA256 differs")
    return raw,expected

def rust_binary():
    return verified_binary(BINARY,BINARY_SHA)

@contextmanager
def sealed_executable(binary):
    # Execute the exact SHA-verified bytes, not a re-opened mutable path.
    # Linux-only disposable original executor; absence of sealed memory
    # execution is a hard refusal rather than a less strict fallback.
    fd = None
    try:
        import fcntl
        fd = os.memfd_create("talyx-workspace-recovery",
                             os.MFD_CLOEXEC | os.MFD_ALLOW_SEALING)
        with os.fdopen(os.dup(fd), "wb") as executable:
            executable.write(binary)
            executable.flush()
        os.fchmod(fd, 0o500)
        if sys.platform!="linux":
            raise ValueError("Sealed Rust recovery execution is Linux-only")
        # Python builds may omit these constants even on Linux. Use the
        # exact Linux UAPI definitions (linux/fcntl.h and asm-generic/fcntl.h)
        # and independently read the kernel seal mask back. Never execute
        # an unsealed file on an unsupported runtime.
        add=getattr(fcntl,"F_ADD_SEALS",1024+9)
        get=getattr(fcntl,"F_GET_SEALS",1024+10)
        seals=(getattr(fcntl,"F_SEAL_WRITE",0x0008)|getattr(fcntl,"F_SEAL_GROW",0x0004)|
               getattr(fcntl,"F_SEAL_SHRINK",0x0002)|getattr(fcntl,"F_SEAL_SEAL",0x0001))
        fcntl.fcntl(fd,add,seals)
        if fcntl.fcntl(fd,get)&seals!=seals:
            raise ValueError("Rust recovery executable was not sealed")
        yield fd
    except (ImportError,AttributeError,OSError,subprocess.TimeoutExpired) as exc:
        raise ValueError("Rust recovery decision unavailable; no fallback") from exc
    finally:
        if fd is not None:
            os.close(fd)

def sealed_run(binary,raw,*,extra_fds=(),timeout=4):
    with sealed_executable(binary) as fd:
        return subprocess.run([f"/proc/self/fd/{fd}"], input=raw, capture_output=True,
                              pass_fds=(fd,*extra_fds), timeout=timeout, cwd="/tmp",
                              env={"LANG":"C.UTF-8"}, check=False)

def rust_decide(value,*,log=True):
    binary,digest = rust_binary()
    raw = canonical(value)
    if not 0 < len(raw) <= MAX_REQUEST:
        raise ValueError("Rust recovery request too large")
    request_hash = hashlib.sha256(raw).hexdigest()
    result = sealed_run(binary,raw)
    if result.returncode or not 0 < len(result.stdout) <= 1024:
        raise ValueError("Rust recovery decision refused; no fallback")
    try:
        output = orjson.loads(result.stdout)
    except ValueError as exc:
        raise ValueError("Invalid Rust recovery response; no fallback") from exc
    if (not isinstance(output,dict) or set(output)!={"version","requestSha256","decision"}
            or type(output["version"]) is not int or output["version"]!=1
            or output["requestSha256"]!=request_hash
            or not isinstance(output["decision"],str) or output["decision"] not in DECISIONS):
        raise ValueError("Wrong Rust recovery response identity; no fallback")
    if log:
        # Proof of the actual executor's selected decision, not credentials or
        # snapshot data. Only synthetic disposable fixture values reach this.
        print("FIXTURE_RUST_RECOVERY_DECISION", canonical({
            "requestSha256":request_hash, "binarySha256":digest,
            "phase":value["phase"], "decision":output["decision"]}).decode(), flush=True)
    return output["decision"]

def classify_fixture(*evidence):
    engine = os.environ.get(ENGINE)
    if engine is None:
        return python_classify(*evidence)
    if engine != "rust":
        raise ValueError("Unknown disposable recovery engine; no fallback")
    return rust_decide(request(*evidence))
