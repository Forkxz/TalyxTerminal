"""Fail-closed startup admission for unresolved native save checkpoints.

There is deliberately no writer, recovery command, cleanup, or grant here.
The independent SQLite ledger alone does NOT prove a chart mutation committed
atomically with its transaction ID. Also inspect the reserved same-Chart-DB
receipt table read-only, if present. No marker or receipt table is created by
ordinary Host/Chart startup.
"""
from __future__ import annotations

from dataclasses import dataclass
import hashlib
from pathlib import Path
import re
import sqlite3
import stat

import orjson

HOST_MARKER = "platform/native-save-fence.json"
CHART_LEDGER = "modules/chart/native-save-fence.sqlite3"
CHART_DATABASE = "modules/chart/chart.db"
# Stage-16 reserved receipt table; ordinary startup never creates it.
CHART_RECEIPT_TABLE = "native_save_transaction_receipt"
MAX_MARKER = 4096
MAX_LEDGER = 1024 * 1024


class InvalidFence(ValueError):
    pass


class NativeSaveAdmissionBlocked(RuntimeError):
    """Unresolved or invalid durable identity: start no workspace services."""


def _require(condition, message):
    if not condition:
        raise InvalidFence(message)


def _hex(value, length):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{%d}" % length, value) is not None


def _canonical(value):
    return orjson.dumps(value, option=orjson.OPT_SORT_KEYS)


@dataclass(frozen=True)
class FenceMarker:
    transaction: str
    workspace: str
    snapshot: str
    intent_hash: str
    boot: str
    pid: int
    digest: str
    owner: str
    module: str
    phase: str

    def encode(self) -> bytes:
        _require(all(_hex(v, 32) for v in (self.transaction, self.snapshot, self.owner, self.module))
                 and _hex(self.intent_hash, 64), "Invalid durable transaction identity")
        _require(all(isinstance(x, str) and 0 < len(x) <= 160 for x in
                     (self.workspace, self.boot, self.digest)) and type(self.pid) is int and self.pid > 0,
                 "Invalid durable owner identity")
        _require(self.phase in ("pending", "committed", "aborted"), "Unsupported durable fence phase")
        body = {"version": 1, "transaction": self.transaction, "workspace": self.workspace,
                "snapshot": self.snapshot, "intentHash": self.intent_hash, "boot": self.boot,
                "pid": self.pid, "digest": self.digest, "owner": self.owner, "module": self.module,
                "phase": self.phase}
        raw = _canonical({"body": body, "checksum": hashlib.sha256(_canonical(body)).hexdigest()})
        _require(len(raw) <= MAX_MARKER, "Durable marker too large")
        return raw

    @classmethod
    def decode(cls, raw: bytes) -> FenceMarker:
        _require(type(raw) is bytes and 0 < len(raw) <= MAX_MARKER, "Invalid durable marker size/type")
        try:
            outer = orjson.loads(raw)
        except (ValueError, TypeError) as exc:
            raise InvalidFence("Invalid durable marker JSON") from exc
        _require(isinstance(outer, dict) and set(outer) == {"body", "checksum"}
                 and _canonical(outer) == raw, "Noncanonical marker")
        body = outer["body"]
        _require(isinstance(body, dict) and set(body) == {
            "version", "transaction", "workspace", "snapshot", "intentHash", "boot", "pid",
            "digest", "owner", "module", "phase"}
            and type(body["version"]) is int and body["version"] == 1
            and outer["checksum"] == hashlib.sha256(_canonical(body)).hexdigest(), "Invalid marker schema/checksum")
        marker = cls(body["transaction"], body["workspace"], body["snapshot"], body["intentHash"],
                     body["boot"], body["pid"], body["digest"], body["owner"], body["module"], body["phase"])
        _require(marker.encode() == raw, "Invalid durable marker")
        return marker


def _file_info(path: Path, limit: int) -> bool:
    try:
        info = path.lstat()
    except FileNotFoundError:
        return False
    _require(stat.S_ISREG(info.st_mode) and 0 < info.st_size <= limit, "Invalid fence file")
    return True


def _host_marker(path: Path) -> FenceMarker | None:
    if not _file_info(path, MAX_MARKER):
        return None
    with path.open("rb") as file:
        return FenceMarker.decode(file.read(MAX_MARKER + 1))


def _chart_marker(path: Path) -> FenceMarker | None:
    if not _file_info(path, MAX_LEDGER):
        # A surviving WAL, journal or shm alongside a missing ledger is NOT
        # clear. Never use immutable=1: that could ignore a durable WAL commit.
        for suffix in ("-wal", "-shm", "-journal"):
            try:
                path.with_name(path.name + suffix).lstat()
            except FileNotFoundError:
                continue
            raise InvalidFence("Orphaned SQLite fence sidecar")
        return None
    for suffix in ("-wal", "-shm", "-journal"):
        sidecar = path.with_name(path.name + suffix)
        try:
            info = sidecar.lstat()
        except FileNotFoundError:
            continue
        _require(stat.S_ISREG(info.st_mode) and info.st_size <= MAX_LEDGER, "Invalid fence ledger sidecar")
    # Read-only query; rollback/WAL recovery, corruption or lock errors are
    # grounds to block. SQLite may need shared-memory bookkeeping for WAL;
    # this never writes marker rows, changes the schema, or repairs chart.db.
    db = sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True, timeout=0.25)
    try:
        db.execute("PRAGMA query_only=ON")
        db.execute("PRAGMA trusted_schema=OFF")
        db.execute("BEGIN")
        _require(db.execute("SELECT type FROM sqlite_schema WHERE name='native_save_fence'").fetchone()
                 == ("table",), "Invalid fence ledger schema")
        metadata = db.execute("SELECT singleton,length(marker),typeof(marker) FROM native_save_fence LIMIT 2").fetchall()
        _require(len(metadata) == 1 and metadata[0][0] == 1 and metadata[0][2] == "blob"
                 and 0 < metadata[0][1] <= MAX_MARKER, "Missing, oversized or ambiguous Chart fence marker")
        return FenceMarker.decode(db.execute("SELECT marker FROM native_save_fence WHERE singleton=1").fetchone()[0])
    finally:
        db.close()


def database_receipt(path: Path) -> FenceMarker | None:
    """Read the actual Chart SQLite receipt, including committed WAL frames.

    No fixture application, mutation, schema creation or startup release.
    A valid ordinary database with no reserved table is clear. An unreadable
    existing database cannot prove receipt absence and quarantines startup.
    """
    try:
        info = path.lstat()
    except FileNotFoundError:
        for suffix in ("-wal", "-shm", "-journal"):
            try:
                path.with_name(path.name + suffix).lstat()
            except FileNotFoundError:
                continue
            raise InvalidFence("Orphaned Chart database sidecar")
        return None
    _require(stat.S_ISREG(info.st_mode) and info.st_size > 0, "Invalid Chart database")
    for suffix in ("-wal", "-shm", "-journal"):
        try:
            sidecar = path.with_name(path.name + suffix).lstat()
        except FileNotFoundError:
            continue
        _require(stat.S_ISREG(sidecar.st_mode), "Invalid Chart database sidecar")
    db = sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True, timeout=0.25)
    try:
        db.execute("PRAGMA query_only=ON")
        db.execute("PRAGMA trusted_schema=OFF")
        db.execute("BEGIN")
        kind = db.execute("SELECT type FROM sqlite_schema WHERE name=?", (CHART_RECEIPT_TABLE,)).fetchone()
        if kind is None:
            return None
        _require(kind == ("table",), "Invalid Chart receipt schema")
        rows = db.execute(f"SELECT singleton,length(marker),typeof(marker) FROM {CHART_RECEIPT_TABLE} LIMIT 2").fetchall()
        _require(len(rows)==1 and rows[0][0]==1 and rows[0][2]=="blob"
                 and 0 < rows[0][1] <= MAX_MARKER, "Missing, oversized or ambiguous Chart receipt")
        value = db.execute(f"SELECT marker FROM {CHART_RECEIPT_TABLE} WHERE singleton=1").fetchone()[0]
        return FenceMarker.decode(value)
    finally:
        db.close()


def admission_state(root: Path) -> str:
    """Only absence of both participant markers and the DB receipt is clear.

    Terminal markers and orphan/mismatched same-DB receipts also quarantine.
    The result never authorizes a write or grants recovery. Identity comparison
    includes transaction, intent hash, full scope and historical owner, not
    merely equality of the current chart/snapshot images.
    """
    try:
        host = _host_marker(root / HOST_MARKER)
        chart = _chart_marker(root / CHART_LEDGER)
        receipt = database_receipt(root / CHART_DATABASE)
    except (InvalidFence, OSError, sqlite3.Error, ValueError):
        return "invalid"
    if receipt is not None:
        if host is None and chart is None:
            return "chart-db-only"
        if any(marker is not None and marker != receipt for marker in (host, chart)):
            return "conflict"
        # One independent marker missing still quarantines; matching terminal
        # receipts never authorize admission or marker deletion.
    if host is None and chart is None:
        return "clear"
    if host is None:
        return "chart-only"
    if chart is None:
        return "host-only"
    if host != chart:
        return "conflict"
    return "pending" if host.phase == "pending" else "terminal"


def require_clear(root: Path, participant: str) -> None:
    status = admission_state(root)
    if status != "clear":
        # No marker data, paths, session credentials or user record content in
        # logs. An operator must await a verified recovery/reconciliation path.
        raise NativeSaveAdmissionBlocked(
            f"Native save recovery required ({status}); {participant} startup refused. "
            "No automatic recovery or marker deletion is authorized."
        )
