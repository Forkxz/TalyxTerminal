"""Pure exact decision classifier for the distinct dirty-save protocol.

No recovery route, authorization, write, or cleanup. A recovery caller must
prove an independently authorized offline profile and exclusive stopped
participants. Matching image equality is not an operation receipt.
"""
from __future__ import annotations
from typing import Literal
from talyx_sdk.native_save_fence import FenceMarker
from .native_dirty_save import DirtyJournal

Decision=Literal["abort-unapplied","compensate-old","finish-abort-old",
                 "finalize-commit","retain-commit","retain-abort","conflict"]

def classify(journal:DirtyJournal,host: FenceMarker|None,ledger:FenceMarker|None,
             receipt:FenceMarker|None,snapshot:bytes,rows:tuple,edit:dict,
             decision:dict|None=None,plan:dict|None=None)->Decision:
    """Conservative exact classification, including interrupted recovery.
    A new snapshot in the database phase is ambiguous: no recorded
    snapshot-written phase, hence no authorization to overwrite it.
    """
    i=journal.intent
    i.validate()
    if edit!=i.edit:return "conflict"
    for marker in (host,ledger,receipt):
        if marker is not None and marker!=i.marker(marker.phase):return "conflict"
    if snapshot not in (i.before_snapshot,i.after_snapshot) or rows not in (i.before_rows,i.after_rows):
        return "conflict"
    if decision is not None and (decision.get("transaction")!=i.marker().transaction
        or decision.get("intentHash")!=i.marker().intent_hash or decision.get("decision") not in ("commit","abort")):
        return "conflict"
    phase=journal.phase
    old=snapshot==i.before_snapshot
    before=rows==i.before_rows
    phases={m.phase for m in (host,ledger,receipt) if m is not None}
    # A durable commit/abort decision must not be contradicted by its other
    # participant markers. Missing independent markers after recorded DB
    # effects are not silently recreated except a proven terminal transition.
    if phase=="committed":
        if old or before or receipt is None or receipt.phase not in ("pending","committed") or "aborted" in phases:
            return "conflict"
        if decision is not None and decision["decision"]!="commit":return "conflict"
        if host is None or ledger is None:return "conflict"
        return "finalize-commit" if receipt.phase=="pending" else "retain-commit"
    if phase=="aborted":
        if not old or not before or receipt is None or receipt.phase!="aborted" or "committed" in phases:
            return "conflict"
        if decision is not None and decision["decision"]!="abort":return "conflict"
        if host is None or ledger is None:return "conflict"
        return "retain-abort"
    if "committed" in phases or (decision is not None and decision["decision"]=="commit"):
        return "conflict"
    if phase=="prepared":
        if not old:return "conflict"
        if receipt is None and before and phases<={"pending"}:return "abort-unapplied"
        if not before and receipt==i.marker() and host==i.marker() and ledger==i.marker():
            return "compensate-old"
        return "conflict"
    if phase=="database":
        # Receipt is necessary, but not proof of a file write that had not yet
        # been durably recorded by Host.
        if not old or before or receipt!=i.marker() or host!=i.marker() or ledger!=i.marker():return "conflict"
        return "compensate-old"
    if phase=="snapshot":
        # Even a recorded after-replace phase without durable decision is
        # quarantined in this bounded checkpoint. No snapshot compensation
        # of an ambiguous after-replace condition is authorized.
        return "conflict"
    if phase=="abort-requested":
        # Stage39 live abort may only precede file replacement. The recovery
        # plan proves a no-effect abort if the offline operation interrupted
        # after recording its intent but before creating its receipt.
        unapplied=plan=={"transaction":i.marker().transaction,"intentHash":i.marker().intent_hash,
                        "sourcePhase":"prepared","kind":"abort-unapplied"}
        if not old:return "conflict"
        if receipt is None and old and before and unapplied and phases<={"pending"}:return "abort-unapplied"
        if host is None or ledger is None:return "conflict"
        if not before and receipt==i.marker() and phases<={"pending"}:
            return "compensate-old"
        if before and receipt==i.marker("aborted") and phases<={"pending","aborted"}:
            return "finish-abort-old"
    return "conflict"
