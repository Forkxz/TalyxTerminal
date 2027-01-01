"""Pure same-Chart-database receipt/recovery decision model.

No production mutation, lock acquisition, startup release, reconciliation or
write grant. A future coordinated participant must prove both admission markers,
ownership and exclusive recovery scope before applying a decision. The stage-15
disposable participant demonstrates the SQLite transaction and file order.
"""
from __future__ import annotations

import hashlib
from typing import Literal

import orjson

from talyx_sdk.native_save_fence import FenceMarker

from .native_journal import Image, Intent, Journal

Decision = Literal["abort-unapplied", "compensate-database", "finish-abort",
                   "finalize-commit", "retain-commit", "retain-abort", "conflict"]


def identity(intent: Intent, phase: str = "pending") -> FenceMarker:
    """Exact immutable intent digest + historical owner, not an authorization."""
    intent.validate()
    digest = hashlib.sha256(orjson.dumps(intent.payload(), option=orjson.OPT_SORT_KEYS)).hexdigest()
    marker = FenceMarker(intent.txn, intent.workspace, intent.snapshot_id, digest, intent.boot,
                         intent.pid, intent.digest, intent.owner, intent.module, phase)
    marker.encode()
    return marker


def decide(journal: Journal, receipt: FenceMarker | None, current: Image) -> Decision:
    """Classify only exact, transaction-proven states (both stores under exclusion).

    A pending receipt must have been committed atomically with the complete
    scoped after rows in chart.db. An aborted receipt is atomically committed
    with the before rows. Neither image equality nor the independent startup
    marker ledger proves either. Unknown values or identity mismatches block all
    writes, including compensation. The durable Host journal is the commit
    decision; a pending receipt may be finalized only after that decision.
    """
    journal.intent.validate()
    a, b = journal.intent.before, journal.intent.after
    if receipt is not None:
        if receipt.phase not in ("pending", "committed", "aborted"):
            return "conflict"
        if receipt != identity(journal.intent, receipt.phase):
            return "conflict"

    phase = journal.phase
    if phase == "committed":
        if current != b or receipt is None:
            return "conflict"
        if receipt.phase == "pending":
            return "finalize-commit"
        return "retain-commit" if receipt.phase == "committed" else "conflict"
    if phase == "aborted":
        return "retain-abort" if current == a and receipt is not None and receipt.phase == "aborted" else "conflict"
    if phase not in ("prepared", "database", "snapshot"):
        return "conflict"
    if receipt is None:
        # A missing same-DB receipt cannot prove a mutation occurred, even if
        # both images already equal the candidate. Only no effects is safe.
        return "abort-unapplied" if phase == "prepared" and current == a else "conflict"
    if current.snapshot not in (a.snapshot, b.snapshot):
        return "conflict"
    if phase == "prepared" and current.snapshot != a.snapshot:
        return "conflict"
    if receipt.phase == "pending":
        if current.rows != b.rows:
            return "conflict"
        # In this ordering the snapshot marker has already fsynced candidate
        # bytes; compensation restores DB+receipt first, never file first.
        if phase == "snapshot" and current.snapshot != b.snapshot:
            return "conflict"
        return "compensate-database"
    if receipt.phase == "aborted" and current.rows == a.rows:
        return "finish-abort"
    return "conflict"
