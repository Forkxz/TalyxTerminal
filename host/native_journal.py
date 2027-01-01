"""Pure, bounded checkpoint format and recovery classifier; no write authorization.

This is an offline durability preflight, NOT production recovery. The current
Host/Chart owner fences and ordinary Electron saves do not yet share a durable
transaction lock. No production route calls this module or applies its result.
"""
from __future__ import annotations

import base64
import hashlib
import re
from dataclasses import dataclass
from typing import Literal

import orjson

from talyx_sdk.errors import ContractError

from .native_save import chart_manifest

MAX_IMAGE = 4 * 1024 * 1024
MAX_JOURNAL = 32 * 1024 * 1024
Phase = Literal["prepared", "database", "snapshot", "committed", "aborted"]
Row = tuple[str, str, int, str, int, str]
PHASES = ("prepared", "database", "snapshot", "committed", "aborted")


class JournalConflict(ValueError):
    """Inconsistent or unrecognized state. Never use an image to repair it."""


def _require(condition, message: str) -> None:
    if not condition:
        raise JournalConflict(message)


def _hex(value, width: int) -> bool:
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{%d}" % width, value) is not None


def _digest(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def _parse(raw: bytes):
    try:
        return orjson.loads(raw)
    except (ValueError, TypeError) as exc:
        raise JournalConflict("Invalid checkpoint JSON") from exc


def _canonical(value) -> bytes:
    return orjson.dumps(value, option=orjson.OPT_SORT_KEYS)


@dataclass(frozen=True)
class Image:
    """Exact serialized snapshot and every Chart row in the scoped workspace."""
    snapshot: bytes
    rows: tuple[Row, ...]

    def validate(self, workspace: str, snapshot_id: str) -> dict:
        _require(isinstance(self.snapshot, bytes) and 0 < len(self.snapshot) <= MAX_IMAGE,
                 "Snapshot size is invalid")
        record = _parse(self.snapshot)
        _require(isinstance(record, dict) and record.get("workspaceId") == workspace
                 and record.get("snapshotId") == snapshot_id, "Snapshot scope mismatch")
        _require(all(k in record for k in ("name", "summary", "workspace", "savedAt", "revision")),
                 "Incomplete snapshot")
        revision = _digest(_canonical({k: record[k] for k in ("name", "summary", "workspace")}))
        _require(record["revision"] == revision, "Snapshot revision hash mismatch")
        _require(isinstance(record["workspace"], dict), "Invalid workspace layout")
        try:
            manifest = {x["chartId"]: x["revision"] for x in chart_manifest(record["workspace"])}
        except ContractError as exc:
            raise JournalConflict("Unsupported or incomplete Chart manifest") from exc
        _require(1 <= len(self.rows) <= 8 and all(isinstance(row, tuple) and len(row) == 6 for row in self.rows),
                 "Invalid Chart inventory")
        _require(all(isinstance(row[0], str) for row in self.rows), "Invalid Chart identity")
        ids = [row[0] for row in self.rows]
        _require(ids == sorted(set(ids)) and set(ids) == set(manifest), "Chart inventory mismatch")
        total = 0
        for cid, ws, rev, doc, saved_rev, saved_doc in self.rows:
            _require(ws == workspace and type(rev) is int and type(saved_rev) is int
                     and rev == saved_rev == manifest[cid], "Chart scope/revision mismatch")
            _require(isinstance(doc, str) and doc == saved_doc, "Unflushed Chart")
            total += len(doc.encode("utf-8")) + len(saved_doc.encode("utf-8"))
            _require(total <= MAX_IMAGE, "Chart image too large")
            parsed = _parse(doc.encode("utf-8"))
            _require(isinstance(parsed, dict) and parsed.get("id") == cid, "Chart document identity mismatch")
        return record

    def encode(self) -> dict:
        return {"snapshot": base64.b64encode(self.snapshot).decode("ascii"), "rows": self.rows}

    @classmethod
    def decode(cls, value: dict) -> Image:
        _require(isinstance(value, dict) and set(value) == {"snapshot", "rows"}, "Invalid checkpoint image")
        _require(isinstance(value["snapshot"], str) and len(value["snapshot"]) <= MAX_IMAGE * 2
                 and isinstance(value["rows"], list) and len(value["rows"]) <= 8
                 and all(isinstance(row, list) for row in value["rows"]), "Oversized or malformed image")
        try:
            return cls(base64.b64decode(value["snapshot"], validate=True), tuple(tuple(row) for row in value["rows"]))
        except (ValueError, TypeError) as exc:
            raise JournalConflict("Invalid image encoding") from exc


@dataclass(frozen=True)
class Intent:
    """Scope and historical owner identity, not a reusable capability/secret.

    Generation/boot/PID record provenance. Recovery cannot use them to grant a
    new process authority. No session token or route secret is persisted.
    """
    txn: str
    workspace: str
    snapshot_id: str
    boot: str
    pid: int
    digest: str
    owner: str
    module: str
    before: Image
    after: Image

    def validate(self) -> None:
        for value in (self.txn, self.snapshot_id, self.owner, self.module):
            _require(_hex(value, 32), "Invalid transaction or owner generation")
        _require(isinstance(self.workspace, str) and 0 < len(self.workspace) <= 128
                 and isinstance(self.boot, str) and 0 < len(self.boot) <= 128
                 and type(self.pid) is int and self.pid > 0
                 and isinstance(self.digest, str) and 0 < len(self.digest) <= 128, "Invalid owner scope")
        a, b = self.before.validate(self.workspace, self.snapshot_id), self.after.validate(self.workspace, self.snapshot_id)
        old = {r[0]: r[2] for r in self.before.rows}
        new = {r[0]: r[2] for r in self.after.rows}
        _require(set(old) == set(new) and all(new[k] >= old[k] for k in old)
                 and any(new[k] > old[k] for k in old), "Checkpoint must advance existing Chart revisions")
        _require(a["revision"] != b["revision"], "Snapshot did not advance")
        for previous, current in zip(self.before.rows, self.after.rows, strict=True):
            _require(current[2] != previous[2] or current == previous, "Chart changed without advancing revision")
        # This checkpoint only changes chart revisions in the existing layout.
        # All other (including opaque unknown) snapshot fields must survive,
        # except the actual Host-generated savedAt and revision metadata.
        for record, revisions in ((a, old), (b, old)):
            for panel in record["workspace"]["panels"]:
                captured = panel["state"]["state"]["revisions"]
                panel["state"]["state"]["revisions"] = {cid: revisions[cid] for cid in captured}
            record.pop("revision")
            record.pop("savedAt")
        _require(_canonical(a) == _canonical(b), "Unrelated or opaque snapshot state changed")

    def payload(self) -> dict:
        return {"version": 1, "transaction": self.txn, "workspace": self.workspace, "snapshotId": self.snapshot_id,
                "boot": self.boot, "pid": self.pid, "digest": self.digest, "owner": self.owner,
                "module": self.module, "before": self.before.encode(), "after": self.after.encode()}


@dataclass(frozen=True)
class Journal:
    intent: Intent
    phase: Phase

    def encode(self) -> bytes:
        self.intent.validate()
        _require(self.phase in PHASES, "Unknown durable phase")
        body = {"intent": self.intent.payload(), "phase": self.phase}
        raw = _canonical({"body": body, "checksum": _digest(_canonical(body))})
        _require(len(raw) <= MAX_JOURNAL, "Journal too large")
        return raw

    @classmethod
    def decode(cls, raw: bytes) -> Journal:
        _require(0 < len(raw) <= MAX_JOURNAL, "Journal size is invalid")
        outer = _parse(raw)
        _require(isinstance(outer, dict) and set(outer) == {"body", "checksum"} and _canonical(outer) == raw,
                 "Malformed or noncanonical journal")
        body = outer["body"]
        _require(isinstance(body, dict) and set(body) == {"intent", "phase"}
                 and outer["checksum"] == _digest(_canonical(body)), "Journal checksum mismatch")
        i = body["intent"]
        _require(isinstance(i, dict) and set(i) == {"version", "transaction", "workspace", "snapshotId", "boot", "pid",
                  "digest", "owner", "module", "before", "after"} and type(i["version"]) is int and i["version"] == 1,
                 "Unsupported journal schema")
        intent = Intent(i["transaction"], i["workspace"], i["snapshotId"], i["boot"], i["pid"], i["digest"],
                        i["owner"], i["module"], Image.decode(i["before"]), Image.decode(i["after"]))
        journal = cls(intent, body["phase"])
        _require(journal.encode() == raw, "Malformed journal")
        return journal

    def recovery(self, observed: Image) -> Literal["retain-commit", "retain-abort", "compensate", "conflict"]:
        """Classify exact states only, under a caller-proven exclusive offline scope.

        Before terminal commit, both recognized images (including mixtures) may
        be compensated back. The durable commit marker is the decision point.
        An unknown value on EITHER side stops all recovery writes.
        """
        a, b = self.intent.before, self.intent.after
        if self.phase == "committed":
            return "retain-commit" if observed == b else "conflict"
        if self.phase == "aborted":
            return "retain-abort" if observed == a else "conflict"
        if (observed.snapshot not in (a.snapshot, b.snapshot)
                or observed.rows not in (a.rows, b.rows)):
            return "conflict"
        return "compensate"
